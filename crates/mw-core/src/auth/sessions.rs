//! Вход по логину и паролю, сессии с непрозрачным токеном и сроком по неактивности.

use std::fmt;
use std::sync::OnceLock;

use chrono::{Duration, NaiveDateTime};
use mw_db::entity::{role, session, user};
use mw_domain::permission::PermissionSet;
use mw_domain::search::normalize_search;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseTransaction, DbErr, EntityTrait,
    NotSet, QueryFilter, Set,
};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};

use super::password::{hash_password, verify_password};
use super::roles::parse_permissions;
use super::users::{signs_in_condition, user_signs_in};
use super::{PasswordScheme, User};

/// Сессия без обращений живёт столько дней.
pub const SESSION_IDLE_DAYS: i64 = 30;
/// `last_seen_at` обновляется не чаще, чем раз в столько секунд.
pub const LAST_SEEN_THROTTLE_SECS: i64 = 60;

/// Результат входа. Открытый токен возвращается один раз; в БД лежит только его sha256.
#[derive(Clone)]
pub struct Session {
    pub token: String,
    pub user: User,
    pub permissions: PermissionSet,
}

enum CommitOutcome {
    Session(Session),
    Stale,
    /// Другое устройство уже заменило старый хэш или сотрудник сменил пароль.
    Upgraded(user::Model),
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("token", &"***")
            .field("user", &self.user)
            .field("permissions", &self.permissions)
            .finish()
    }
}

fn internal(msg: &str) -> CoreError {
    CoreError::Internal(msg.to_owned())
}

/// 32 случайных байта из ОС в hex (64 символа).
pub(crate) fn new_token() -> Result<String, CoreError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| internal("не удалось получить случайные байты"))?;
    Ok(hex::encode(bytes))
}

pub(crate) fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Нужна ли «холостая» проверка Argon2 при отказе: когда настоящая Argon2-проверка не выполнялась
/// (неизвестный логин, старая схема SHA-1 или неизвестная схема).
fn needs_dummy_verify(scheme: Option<PasswordScheme>) -> bool {
    scheme != Some(PasswordScheme::Argon2)
}

/// За время ожидания писателя сотрудник мог потерять доступ или сменить роль.
/// Новых прав поверх тех, с которыми пришёл запрос, не выдаём.
async fn current_actor(tx: &DatabaseTransaction, actor: &Actor) -> Result<Actor, CoreError> {
    let Some(id) = actor.user_id() else {
        return Ok(actor.clone());
    };
    let user = user::Entity::find_by_id(id)
        .filter(signs_in_condition())
        .one(tx)
        .await?
        .ok_or(CoreError::Unauthenticated)?;
    let current = current_permissions(tx, user.role_id).await?;
    let mut permissions = PermissionSet::empty();
    for p in actor.permissions().iter().filter(|&p| current.contains(p)) {
        permissions.insert(p);
    }
    Ok(actor_for(&user, permissions))
}

impl Core {
    /// Получает блокировку записи и перечитывает доступ сотрудника перед командой.
    pub(crate) async fn begin_write_as(
        &self,
        actor: &Actor,
    ) -> Result<(DatabaseTransaction, Actor), CoreError> {
        let tx = self.begin_write().await?;
        let current = current_actor(&tx, actor).await?;
        Ok((tx, current))
    }

    pub async fn login(
        &self,
        login: &str,
        password: &str,
        device_label: &str,
    ) -> Result<Session, CoreError> {
        self.login_with_check(login, password, device_label, || ())
            .await
    }

    /// Как `login`, с уведомлением о начале проверки (в том числе для неизвестного логина).
    pub async fn login_with_check(
        &self,
        login: &str,
        password: &str,
        device_label: &str,
        on_check: impl FnOnce(),
    ) -> Result<Session, CoreError> {
        let login = login.trim();
        // Кто не может войти (отключён, без входа, без пароля), отвечает так же, как неизвестный
        // логин: тот же отказ за то же время.
        let found = user::Entity::find()
            .filter(user::Column::LoginKey.eq(normalize_search(login)))
            .one(&self.db)
            .await?
            .filter(user_signs_in);

        // Схема учётной записи; у неизвестного логина её нет.
        let scheme = found
            .as_ref()
            .and_then(|u| PasswordScheme::from_code(&u.password_scheme));
        let hash = found.as_ref().map(|u| u.password_hash.clone());
        let plain = password.to_owned();
        let verified = self
            .hash_gate
            .run_with_start(on_check, move || {
                let ok = scheme
                    .zip(hash)
                    .is_some_and(|(scheme, hash)| verify_password(scheme, &hash, &plain));
                // Любой отказ стоит примерно одного Argon2, чтобы не выдавать тип учётной записи.
                if !ok && needs_dummy_verify(scheme) {
                    static DUMMY: OnceLock<String> = OnceLock::new();
                    let stored =
                        DUMMY.get_or_init(|| hash_password("пустышка").unwrap_or_default());
                    verify_password(PasswordScheme::Argon2, stored, &plain);
                }
                ok
            })
            .await?;
        let Some(u) = found.filter(|_| verified) else {
            self.record_failed_login(login).await?;
            return Err(CoreError::InvalidCredentials);
        };

        let upgraded = if scheme == Some(PasswordScheme::LegacySha1) {
            {
                let plain = password.to_owned();
                Some(self.hash_gate.run(move || hash_password(&plain)).await??)
            }
        } else {
            None
        };
        match self.commit_login(u, upgraded, device_label).await? {
            CommitOutcome::Session(session) => return Ok(session),
            CommitOutcome::Upgraded(fresh) => {
                // Проверяем новый хэш один раз вне транзакции. Это продолжение той же попытки.
                let hash = fresh.password_hash.clone();
                let plain = password.to_owned();
                if self
                    .hash_gate
                    .run(move || verify_password(PasswordScheme::Argon2, &hash, &plain))
                    .await?
                    && let CommitOutcome::Session(session) =
                        self.commit_login(fresh, None, device_label).await?
                {
                    return Ok(session);
                }
            }
            CommitOutcome::Stale => {}
        }
        self.record_failed_login(login).await?;
        Err(CoreError::InvalidCredentials)
    }

    /// Создаёт сессию в одной транзакции, заново проверив пользователя: пароль не менялся
    /// (`u.password_hash` тот же, что проверен), он всё ещё активен и может входить.
    /// `upgraded` — новый хэш Argon2 для пользователя со старой схемой.
    async fn commit_login(
        &self,
        u: user::Model,
        upgraded: Option<String>,
        device_label: &str,
    ) -> Result<CommitOutcome, CoreError> {
        let tx = self.begin_write().await?;
        let upgrade_applied = if let Some(hash) = upgraded {
            let res = user::Entity::update_many()
                .col_expr(user::Column::PasswordHash, Expr::value(hash))
                .col_expr(
                    user::Column::PasswordScheme,
                    Expr::value(PasswordScheme::Argon2.as_str()),
                )
                .filter(user::Column::Id.eq(u.id))
                .filter(user::Column::PasswordHash.eq(u.password_hash.clone()))
                .filter(signs_in_condition())
                .exec(&tx)
                .await?;
            Some(res.rows_affected == 1)
        } else {
            None
        };
        // За время проверки пароля могли поменять имя или роль. В ответ, права
        // и журнал должна попасть одна и та же актуальная запись.
        let Some(current) = user::Entity::find_by_id(u.id)
            .one(&tx)
            .await?
            .filter(user_signs_in)
        else {
            tx.rollback().await?;
            return Ok(CommitOutcome::Stale);
        };
        let still_valid =
            upgrade_applied.unwrap_or_else(|| current.password_hash == u.password_hash);
        if !still_valid {
            tx.rollback().await?;
            return Ok(
                if upgrade_applied == Some(false)
                    && current.password_scheme == PasswordScheme::Argon2.as_str()
                {
                    CommitOutcome::Upgraded(current)
                } else {
                    CommitOutcome::Stale
                },
            );
        }
        let session = self.insert_session(&tx, current, device_label).await?;
        tx.commit().await?;
        Ok(CommitOutcome::Session(session))
    }

    /// Повторная проверка сеанса внутри транзакции не продлевает срок его действия.
    pub(crate) async fn session_user_id(
        &self,
        db: &impl ConnectionTrait,
        hash: &str,
    ) -> Result<i64, CoreError> {
        session::Entity::find()
            .filter(session::Column::TokenHash.eq(hash))
            .one(db)
            .await?
            .filter(|s| {
                s.last_seen_at >= self.now_utc().naive_utc() - Duration::days(SESSION_IDLE_DAYS)
            })
            .map(|s| s.user_id)
            .ok_or(CoreError::Unauthenticated)
    }

    /// Проверка сеанса, выдавшего приглашение, идёт внутри транзакции операции телефона.
    pub(crate) async fn mobile_owner(
        &self,
        db: &impl ConnectionTrait,
        hash: &str,
    ) -> Result<user::Model, CoreError> {
        let id = self.session_user_id(db, hash).await?;
        user::Entity::find_by_id(id)
            .one(db)
            .await?
            .filter(user_signs_in)
            .ok_or(CoreError::Unauthenticated)
    }

    pub(crate) async fn insert_session(
        &self,
        tx: &DatabaseTransaction,
        u: user::Model,
        device_label: &str,
    ) -> Result<Session, CoreError> {
        let token = new_token()?;
        let now = self.now_utc().naive_utc();
        session::ActiveModel {
            id: NotSet,
            user_id: Set(u.id),
            token_hash: Set(token_hash(&token)),
            device_label: Set(device_label.trim().to_owned()),
            created_at: Set(now),
            last_seen_at: Set(now),
        }
        .insert(tx)
        .await?;
        let permissions = current_permissions(tx, u.role_id).await?;
        let actor = actor_for(&u, permissions.clone());
        write_audit(
            tx,
            self.now(),
            &actor,
            NewAuditEntry {
                action: "user.login",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Вход: {}", u.login),
                details: Some(json!({ "device": device_label.trim() })),
            },
        )
        .await?;
        Ok(Session {
            token,
            user: u.into(),
            permissions,
        })
    }

    async fn record_failed_login(&self, login: &str) -> Result<(), CoreError> {
        // Набранный текст в журнал не попадает (в поле логина могли ввести пароль): пишем только
        // сохранённый логин существующей учётной записи.
        let stored_login = user::Entity::find()
            .filter(user::Column::LoginKey.eq(normalize_search(login)))
            .one(&self.db)
            .await?
            .map(|u| u.login)
            .filter(|l| !l.is_empty());
        let who = stored_login.unwrap_or_else(|| "неизвестный логин".to_owned());
        let tx = self.begin_write().await?;
        let actor = Actor {
            user_id: None,
            name: who.clone(),
            permissions: PermissionSet::empty(),
        };
        write_audit(
            &tx,
            self.now(),
            &actor,
            NewAuditEntry {
                action: "user.login_failed",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Неудачный вход: {who}"),
                details: None,
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Права берутся из роли на момент вызова. Устаревшая сессия удаляется.
    pub async fn authenticate(&self, token: &str) -> Result<Actor, CoreError> {
        let hash = token_hash(token);
        let Some(s) = session::Entity::find()
            .filter(session::Column::TokenHash.eq(hash))
            .one(&self.db)
            .await?
        else {
            return Err(CoreError::Unauthenticated);
        };
        let now = self.now_utc().naive_utc();
        if s.last_seen_at < now - Duration::days(SESSION_IDLE_DAYS) {
            self.delete_session(s.id).await?;
            return Err(CoreError::Unauthenticated);
        }
        let u = user::Entity::find_by_id(s.user_id)
            .one(&self.db)
            .await?
            .filter(user_signs_in)
            .ok_or(CoreError::Unauthenticated)?;
        let permissions = current_permissions(&self.db, u.role_id).await?;
        // До перехода на UTC отметки хранились по часам предприятия, в том числе «из будущего».
        if (now - s.last_seen_at).abs() > Duration::seconds(LAST_SEEN_THROTTLE_SECS)
            && let Err(error) = self.touch_session(s.id, now).await
        {
            // Сеанс и права уже проверены. Если база занята импортом,
            // обновление активности повторится при следующем запросе.
            tracing::warn!(%error, "не удалось обновить время активности сеанса");
        }
        Ok(actor_for(&u, permissions))
    }

    async fn touch_session(&self, id: i64, now: NaiveDateTime) -> Result<(), CoreError> {
        let tx = self.begin_write().await?;
        session::ActiveModel {
            id: Set(id),
            last_seen_at: Set(now),
            ..Default::default()
        }
        .update(&tx)
        .await
        .map(|_| ())
        .or_else(|e| match e {
            // Сеанс удалили при выходе между чтением и записью.
            DbErr::RecordNotUpdated => Ok(()),
            other => Err(other),
        })?;
        tx.commit().await?;
        Ok(())
    }

    /// Удаляет сессию; если её нет — тоже успех.
    pub async fn logout(&self, token: &str) -> Result<(), CoreError> {
        let tx = self.begin_write().await?;
        session::Entity::delete_many()
            .filter(session::Column::TokenHash.eq(token_hash(token)))
            .exec(&tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn delete_session(&self, id: i64) -> Result<(), CoreError> {
        let tx = self.begin_write().await?;
        session::Entity::delete_by_id(id).exec(&tx).await?;
        tx.commit().await?;
        Ok(())
    }
}

pub(crate) async fn current_permissions(
    db: &impl ConnectionTrait,
    role_id: i64,
) -> Result<PermissionSet, CoreError> {
    Ok(match role::Entity::find_by_id(role_id).one(db).await? {
        Some(r) => parse_permissions(&r.permissions),
        None => PermissionSet::empty(),
    })
}

pub(crate) fn actor_for(u: &user::Model, permissions: PermissionSet) -> Actor {
    let name = if u.display_name.is_empty() {
        u.login.clone()
    } else {
        u.display_name.clone()
    };
    Actor {
        user_id: Some(u.id),
        name,
        permissions,
    }
}

#[cfg(test)]
mod tests {
    use mw_domain::permission::PermissionSet;

    use super::*;

    #[test]
    fn session_debug_hides_token() {
        let s = Session {
            token: "секретный-токен-abc123".into(),
            user: User {
                id: 1,
                login: "ирина".into(),
                display_name: String::new(),
                role_id: 1,
                active: true,
                can_sign_in: true,
                is_master: false,
                has_password: true,
                created_at: Default::default(),
                version: 1,
            },
            permissions: PermissionSet::empty(),
        };
        let text = format!("{s:?}");
        assert!(text.contains("\"***\"") && !text.contains("abc123"));
    }

    #[test]
    fn dummy_verify_needed_unless_argon2_was_checked() {
        assert!(!needs_dummy_verify(Some(PasswordScheme::Argon2)));
        assert!(needs_dummy_verify(Some(PasswordScheme::LegacySha1)));
        assert!(needs_dummy_verify(None));
    }

    #[tokio::test]
    async fn login_commit_rejects_user_changed_after_verification() {
        use mw_db::entity::user as u;
        for (label, db) in mw_db::testing::all_backends().await {
            let clock = std::sync::Arc::new(crate::FixedClock::new(chrono::Utc::now()));
            let core = Core::open(db, clock, "UTC").await.unwrap();
            let now = core.now();
            let mk = |login: &str, hash: &str, scheme: &str| u::ActiveModel {
                login: Set(login.into()),
                login_key: Set(login.into()),
                display_name: Set(String::new()),
                role_id: Set(1),
                password_hash: Set(hash.into()),
                password_scheme: Set(scheme.into()),
                active: Set(true),
                created_at: Set(now),
                updated_at: Set(now),
                version: Set(1),
                ..Default::default()
            };
            let legacy = mk("old", "aaaa", "legacy_sha1")
                .insert(core.db())
                .await
                .unwrap();
            let modern = mk("new", "bbbb", "argon2").insert(core.db()).await.unwrap();
            // «Верифицированные» модели устарели: пароль сменили, а второго пользователя отключили.
            u::ActiveModel {
                id: Set(legacy.id),
                password_hash: Set("cccc".into()),
                password_scheme: Set("argon2".into()),
                ..Default::default()
            }
            .update(core.db())
            .await
            .unwrap();
            u::ActiveModel {
                id: Set(modern.id),
                active: Set(false),
                ..Default::default()
            }
            .update(core.db())
            .await
            .unwrap();

            let res = core
                .commit_login(legacy.clone(), Some("новый-хэш".into()), "x")
                .await
                .unwrap();
            assert!(
                matches!(res,CommitOutcome::Upgraded(fresh) if fresh.password_hash=="cccc"),
                "{label}"
            );
            let res = core.commit_login(modern.clone(), None, "x").await.unwrap();
            assert!(matches!(res, CommitOutcome::Stale), "{label}");
            let kept = u::Entity::find_by_id(legacy.id)
                .one(core.db())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(kept.password_hash, "cccc", "{label}");
            assert_eq!(
                session::Entity::find().all(core.db()).await.unwrap().len(),
                0
            );
            // Актуальная модель проходит.
            let fresh = u::Entity::find_by_id(legacy.id)
                .one(core.db())
                .await
                .unwrap()
                .unwrap();
            assert!(
                matches!(
                    core.commit_login(fresh, None, "x").await.unwrap(),
                    CommitOutcome::Session(_)
                ),
                "{label}"
            );

            // Смена роли, в отличие от отключения, сохраняет возможность входа.
            // Первый ответ должен совпасть с последующим чтением сеанса.
            let role = role::Entity::find()
                .filter(role::Column::Name.eq(mw_db::roles::RECEPTIONIST_ROLE))
                .one(core.db())
                .await
                .unwrap()
                .unwrap();
            for (login, scheme, upgraded) in [
                ("modern", "argon2", None),
                ("legacy", "legacy_sha1", Some("другой-хэш".into())),
            ] {
                let tx = core.begin_write().await.unwrap();
                let before = mk(login, "aaaa", scheme).insert(&tx).await.unwrap();
                tx.commit().await.unwrap();
                let updated = core
                    .update_user(
                        &Actor::unrestricted("Администратор"),
                        before.id,
                        before.version,
                        crate::UserPatch {
                            display_name: Some("Приёмщик".into()),
                            role_id: Some(role.id),
                            ..Default::default()
                        },
                    )
                    .await
                    .unwrap();
                let CommitOutcome::Session(session) =
                    core.commit_login(before, upgraded, "x").await.unwrap()
                else {
                    panic!("{label} {scheme}: смена роли не отменяет вход")
                };
                let actor = core.authenticate(&session.token).await.unwrap();
                assert_eq!(
                    &session.permissions,
                    actor.permissions(),
                    "{label} {scheme}"
                );
                assert_eq!(session.user.role_id, updated.role_id);
                assert_eq!(session.user.display_name, updated.display_name);
                assert_eq!(session.user.version, updated.version);
            }
        }
    }

    #[test]
    fn token_is_64_hex_and_hash_is_sha256() {
        let t = new_token().unwrap();
        assert_eq!(t.len(), 64);
        assert!(
            t.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        assert_eq!(
            token_hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
