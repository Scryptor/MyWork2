//! Объединение учётных записей одного сотрудника.

use std::collections::{HashMap, HashSet};
use std::fmt;

use mw_db::entity::{
    assignment, assignment_assignee, audit_log, legacy_row, order, order_comment, order_part,
    order_payment, payment_request, returned_part_request, session, setting, stock_entry_request,
    user,
};
use mw_domain::{permission::Permission, search::normalize_search, validation::FieldError};
use sea_orm::sea_query::{Expr, OnConflict, Query};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, DatabaseTransaction, EntityTrait, ExprTrait,
    QueryFilter, QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    ENTITY, PasswordScheme, User, accounts, all_roles, all_users, role_permissions, shown_name,
    signs_in, user_signs_in, would_lock_out,
};
use crate::{
    Actor, Core, CoreError, NewAuditEntry, VersionedId, settings, sql::ID_CHUNK, write_audit,
};

/// Объединение нескольких пользователей в одного.
#[derive(Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MergeUsers {
    /// Пользователь, чьи имя, логин и настройки входа останутся.
    pub target_id: i64,
    /// Версия оставляемой записи.
    pub target_version: i64,
    /// Остальные записи с версиями, без повторов и без оставляемой записи.
    pub sources: Vec<VersionedId>,
    /// Одна из ролей выбранных пользователей и её версия. При разных ролях выбор обязателен.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub role: Option<VersionedId>,
    /// Новый пароль. Обязателен, если у кого-то из выбранных уже был пароль.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub password: Option<String>,
}

impl fmt::Debug for MergeUsers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MergeUsers")
            .field("target_id", &self.target_id)
            .field("target_version", &self.target_version)
            .field("sources", &self.sources)
            .field("role", &self.role)
            .field("password", &self.password.as_ref().map(|_| "***"))
            .finish()
    }
}

fn validation(field: &'static str, code: &'static str) -> CoreError {
    CoreError::Validation(vec![FieldError::new(field, code)])
}

impl Core {
    /// Сеансы всех выбранных пользователей закрываются в той же транзакции.
    pub async fn merge_users(&self, actor: &Actor, m: MergeUsers) -> Result<User, CoreError> {
        actor.require(Permission::UsersManage)?;
        let ids: HashSet<_> = m.sources.iter().map(|s| s.id).collect();
        if ids.is_empty() || ids.len() != m.sources.len() || ids.contains(&m.target_id) {
            return Err(validation("sources", "invalid"));
        }

        // Argon2 не должен задерживать других писателей.
        let hash = match &m.password {
            Some(password) => Some(
                self.checked_hash(password)
                    .await?
                    .map_err(|e| CoreError::Validation(vec![e]))?,
            ),
            None => None,
        };
        let tx = self.begin_write().await?;
        let users = all_users(&tx).await?;
        let by_id: HashMap<_, _> = users.iter().map(|u| (u.id, u)).collect();
        let roles = all_roles(&tx).await?;
        let perms = role_permissions(&roles);
        // Пока считался хэш, самого администратора могли отключить или лишить права.
        if let Some(id) = actor.user_id() {
            let current = by_id
                .get(&id)
                .filter(|u| user_signs_in(u))
                .ok_or(CoreError::Unauthenticated)?;
            if !perms
                .get(&current.role_id)
                .is_some_and(|p| p.contains(Permission::UsersManage))
            {
                return Err(CoreError::Forbidden(Permission::UsersManage));
            }
        }

        let checked = |id, version| {
            let u = *by_id
                .get(&id)
                .ok_or(CoreError::NotFound { entity: ENTITY, id })?;
            if u.version != version {
                return Err(CoreError::Conflict {
                    entity: ENTITY,
                    id,
                    current_version: u.version,
                });
            }
            Ok(u)
        };
        let target = checked(m.target_id, m.target_version)?;
        let sources = m
            .sources
            .iter()
            .map(|s| checked(s.id, s.version))
            .collect::<Result<Vec<_>, _>>()?;
        let role_id = match m.role {
            Some(choice) => {
                if choice.id != target.role_id && !sources.iter().any(|u| u.role_id == choice.id) {
                    return Err(validation("role", "invalid"));
                }
                let role = roles
                    .iter()
                    .find(|r| r.id == choice.id)
                    .ok_or_else(|| validation("role", "invalid"))?;
                // Изменение прав роли не меняет версий пользователей.
                if role.version != choice.version {
                    return Err(CoreError::Conflict {
                        entity: "роль",
                        id: role.id,
                        current_version: role.version,
                    });
                }
                role.id
            }
            None if sources.iter().all(|u| u.role_id == target.role_id) => target.role_id,
            None => return Err(validation("role", "required")),
        };
        if hash.is_none()
            && (!target.password_hash.is_empty()
                || sources.iter().any(|u| !u.password_hash.is_empty()))
        {
            return Err(validation("password", "required"));
        }

        // Проверяем итоговый состав целиком: администратор может перейти на другой логин.
        let before = accounts(&users);
        let mut after: Vec<_> = users
            .iter()
            .filter(|u| u.id != target.id && !ids.contains(&u.id))
            .map(|u| (user_signs_in(u), u.role_id))
            .collect();
        after.push((
            signs_in(
                target.active,
                target.can_sign_in,
                hash.as_deref().unwrap_or_default(),
            ),
            role_id,
        ));
        if would_lock_out((&before, &perms), (&after, &perms)) {
            return Err(validation("target_id", "last_admin"));
        }

        let now = self.now();
        let mut model: user::ActiveModel = target.clone().into();
        model.is_master = Set(target.is_master || sources.iter().any(|u| u.is_master));
        model.role_id = Set(role_id);
        if let Some(hash) = hash {
            model.password_hash = Set(hash);
            model.password_scheme = Set(PasswordScheme::Argon2.as_str().to_owned());
        }
        model.version = Set(target.version + 1);
        model.updated_at = Set(now);
        let updated = model.update(&tx).await?;
        let name = shown_name(&updated);
        crate::master_rates::archive_issues(&tx, &ids, target.id, name).await?;
        let moved_orders = order::Entity::update_many()
            .col_expr(order::Column::MasterUserId, Expr::value(target.id))
            .col_expr(order::Column::Master, Expr::value(name))
            .col_expr(
                order::Column::MasterKey,
                Expr::value(normalize_search(name)),
            )
            .col_expr(order::Column::UpdatedAt, Expr::value(now))
            .col_expr(
                order::Column::Version,
                Expr::col(order::Column::Version).add(1),
            )
            .filter(order::Column::MasterUserId.is_in(ids.iter().copied()))
            .exec(&tx)
            .await?
            .rows_affected;
        let moved_tasks = move_assignments(&tx, &ids, &updated).await?;

        // Старые подписи и тексты не переписываем. Ссылки нужны в том числе для
        // повторной отправки платежа, комментария или списания с тем же ключом.
        move_links(&tx, order_comment::Column::AuthorId, &ids, target.id).await?;
        move_links(&tx, order_payment::Column::AddedById, &ids, target.id).await?;
        move_links(
            &tx,
            mw_db::entity::cash_entry::Column::UserId,
            &ids,
            target.id,
        )
        .await?;
        move_links(
            &tx,
            mw_db::entity::stock_operation::Column::UserId,
            &ids,
            target.id,
        )
        .await?;
        move_links(&tx, stock_entry_request::Column::UserId, &ids, target.id).await?;
        move_links(&tx, payment_request::Column::AddedById, &ids, target.id).await?;
        move_links(&tx, order_part::Column::AddedById, &ids, target.id).await?;
        move_links(
            &tx,
            returned_part_request::Column::AddedById,
            &ids,
            target.id,
        )
        .await?;
        legacy_row::Entity::update_many()
            .col_expr(legacy_row::Column::TargetId, Expr::value(target.id))
            .filter(legacy_row::Column::TargetTable.eq("users"))
            .filter(legacy_row::Column::TargetId.is_in(ids.iter().copied()))
            .exec(&tx)
            .await?;
        // load скрывает отключённых мастеров, поэтому проверяем сохранённое значение.
        let key = "default_master_user_id";
        if let Some(row) = setting::Entity::find_by_id(key).one(&tx).await?
            && let Ok(id) = serde_json::from_str::<i64>(&row.value)
            && ids.contains(&id)
        {
            settings::put(&tx, key, &json!(target.id)).await?;
        }
        session::Entity::delete_many()
            .filter(session::Column::UserId.is_in(ids.iter().copied().chain([target.id])))
            .exec(&tx)
            .await?;

        // Инициатор сам может входить в число удаляемых записей. Записываем его
        // исходный номер до переноса ссылок журнала (включая приём и выдачу).
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "user.merged",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Пользователи объединены в запись «{name}»"),
                details: Some(json!({
                    "actor_id": actor.user_id(),
                    "target": User::from(target.clone()),
                    "sources": sources.into_iter().cloned().map(User::from).collect::<Vec<_>>(),
                    "role_id": role_id,
                    "moved_orders": moved_orders,
                    "moved_assignments": moved_tasks,
                })),
            },
        )
        .await?;
        move_links(&tx, audit_log::Column::UserId, &ids, target.id).await?;
        user::Entity::delete_many()
            .filter(user::Column::Id.is_in(ids))
            .exec(&tx)
            .await?;
        let reloaded = settings::load(&tx).await?;
        self.commit_with_settings(tx, Some(reloaded)).await?;
        self.order_updates.send_replace(());
        Ok(updated.into())
    }
}

async fn move_links<C: ColumnTrait>(
    tx: &DatabaseTransaction,
    column: C,
    ids: &HashSet<i64>,
    target: i64,
) -> Result<(), CoreError>
where
    C::EntityName: EntityTrait<Column = C>,
{
    C::EntityName::update_many()
        .filter(column.is_in(ids.iter().copied()))
        .col_expr(column, Expr::value(target))
        .exec(tx)
        .await?;
    Ok(())
}

/// Поручение, где сотрудник и автор, и исполнитель, получает ровно одну новую версию.
/// Если исполнителей было несколько, оставляем одну связь с основной записью.
async fn move_assignments(
    tx: &DatabaseTransaction,
    ids: &HashSet<i64>,
    target: &user::Model,
) -> Result<u64, CoreError> {
    use assignment::Column as A;
    use assignment_assignee::Column as P;
    let assigned = Query::select()
        .column(P::AssignmentId)
        .from(assignment_assignee::Entity)
        .and_where(P::UserId.is_in(ids.iter().copied()))
        .to_owned();
    let authored = A::AuthorId.is_in(ids.iter().copied());
    let moved = assignment::Entity::update_many()
        .col_expr(A::Version, Expr::col(A::Version).add(1))
        .col_expr(
            A::AuthorId,
            Expr::case(authored.clone(), target.id)
                .finally(Expr::col(A::AuthorId))
                .into(),
        )
        .filter(
            Condition::any()
                .add(authored)
                .add(A::Id.in_subquery(assigned)),
        )
        .exec(tx)
        .await?
        .rows_affected;

    let tasks = assignment_assignee::Entity::find()
        .select_only()
        .column(P::AssignmentId)
        .distinct()
        .filter(P::UserId.is_in(ids.iter().copied()))
        .into_tuple::<i64>()
        .all(tx)
        .await?;
    for chunk in tasks.chunks(ID_CHUNK) {
        assignment_assignee::Entity::insert_many(chunk.iter().map(|id| {
            assignment_assignee::ActiveModel {
                assignment_id: Set(*id),
                user_id: Set(target.id),
                name: Set(shown_name(target).to_owned()),
            }
        }))
        .on_conflict(
            OnConflict::columns([P::AssignmentId, P::UserId])
                .update_column(P::Name)
                .to_owned(),
        )
        .exec_without_returning(tx)
        .await?;
    }
    assignment_assignee::Entity::delete_many()
        .filter(P::UserId.is_in(ids.iter().copied()))
        .exec(tx)
        .await?;
    Ok(moved)
}
