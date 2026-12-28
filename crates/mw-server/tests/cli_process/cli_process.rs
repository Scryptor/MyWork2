#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn server_info(port: u16) -> Option<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream
        .write_all(
            b"GET /api/v1/server-info HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .ok()?;
    let mut text = String::new();
    stream.read_to_string(&mut text).ok()?;
    text.contains("200 OK").then_some(text)
}

/// Запускает `mw-server` с дополнительными флагами и возвращает `setup_required` из `server-info`.
fn setup_required_with(extra: &[&str]) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let port = free_port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mw-server"))
        .args([
            "--timezone",
            "UTC",
            "--log-dir",
            "none",
            "--exit-on-stdin-close",
        ])
        .args(["--listen", &format!("127.0.0.1:{port}")])
        .arg("--data-dir")
        .arg(dir.path())
        .args(extra)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let info = loop {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("сервер вышел до первого ответа: {status}");
        }
        if let Some(text) = server_info(port) {
            break text;
        }
        if Instant::now() >= deadline {
            child.kill().ok();
            child.wait().unwrap();
            panic!("сервер не поднялся");
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    // Дожидаемся ответа на настоящем порту, затем проверяем --exit-on-stdin-close.
    assert!(
        child.try_wait().unwrap().is_none(),
        "сервер вышел до закрытия stdin"
    );
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "сервер завершился с ошибкой: {status}");
            break;
        }
        if Instant::now() >= deadline {
            child.kill().ok();
            child.wait().unwrap();
            panic!("сервер не завершился после закрытия stdin");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    if info.contains("\"setup_required\":true") {
        true
    } else {
        assert!(info.contains("\"setup_required\":false"), "{info}");
        false
    }
}

#[test]
fn assume_setup_flag_marks_a_new_base_as_set_up_and_server_exits_when_stdin_is_closed() {
    assert!(setup_required_with(&[]), "без флага база новая");
    assert!(!setup_required_with(&["--assume-setup"]));
}

#[test]
fn the_final_error_reaches_the_log_file() {
    let dir = tempfile::tempdir().unwrap();
    let missing_ui = dir.path().join("нет-интерфейса");
    let output = Command::new(env!("CARGO_BIN_EXE_mw-server"))
        .args(["--timezone", "UTC", "--listen", "127.0.0.1:0"])
        .arg("--data-dir")
        .arg(dir.path())
        .arg("--ui-dir")
        .arg(&missing_ui)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let logs = dir.path().join("logs");
    let text: String = std::fs::read_dir(&logs)
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    assert!(text.contains("ERROR"), "{text}");
    assert!(text.contains("папка интерфейса не найдена"), "{text}");
}

/// Запускает `mw-server` на папке данных и ждёт выхода; ввод — `input`, затем закрывается (сервер,
/// если всё же поднялся, по `--exit-on-stdin-close` завершается, а не зависает в тесте).
fn run_on(dir: &std::path::Path, args: &[&std::ffi::OsStr], input: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mw-server"))
        .args([
            "--timezone",
            "UTC",
            "--log-dir",
            "none",
            "--listen",
            "127.0.0.1:0",
        ])
        .arg("--exit-on-stdin-close")
        .arg("--data-dir")
        .arg(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn serve_and_import_refuse_a_data_folder_in_use_and_create_admin_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let old = tempfile::tempdir().unwrap();
    let held = mw_server::lock::acquire(&data).unwrap();
    let commands: [&[&std::ffi::OsStr]; 2] = [
        &["serve".as_ref()],
        &["import-legacy".as_ref(), old.path().as_os_str()],
    ];
    for args in commands {
        let output = run_on(&data, args, "");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(
            stderr.contains("уже использует другая копия программы"),
            "{args:?}: {stderr}"
        );
        assert!(
            !data.join("mywork.db").exists(),
            "{args:?}: база не открыта"
        );
    }
    // Администратора можно создать и при работающей программе: это одна короткая запись в базу.
    let output = run_on(
        &data,
        &["create-admin".as_ref(), "--login".as_ref(), "boss".as_ref()],
        "test-password-1\n",
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    drop(held);
    let output = run_on(
        &data,
        &["import-legacy".as_ref(), old.path().as_os_str()],
        "",
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("другая копия"), "замок отпущен: {stderr}");
}

async fn logins(data: &std::path::Path) -> Vec<String> {
    use mw_db::entity::user;
    use sea_orm::{EntityTrait, QueryOrder};
    let db = mw_db::connect(&mw_db::sqlite_url(&data.join("mywork.db")))
        .await
        .unwrap();
    let rows = user::Entity::find()
        .order_by_asc(user::Column::Login)
        .all(&db)
        .await
        .unwrap();
    let _ = db.close().await;
    rows.into_iter().map(|u| u.login).collect()
}

fn create_admin_on(data: &std::path::Path, login: &str) {
    let output = run_on(
        data,
        &["create-admin".as_ref(), "--login".as_ref(), login.as_ref()],
        "test-password-1\n",
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// `mw-server backup`; возвращает путь копии.
fn backup_on(data: &std::path::Path) -> std::path::PathBuf {
    let output = run_on(data, &["backup".as_ref()], "");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = stdout
        .lines()
        .find_map(|l| l.strip_prefix("Копия сохранена: "))
        .unwrap_or_else(|| panic!("{stdout}"))
        .trim()
        .to_string();
    let copy = std::path::PathBuf::from(&path);
    assert!(copy.is_absolute(), "{path}");
    assert!(copy.join("mywork-backup.json").is_file(), "{path}");
    copy
}

#[tokio::test(flavor = "multi_thread")]
async fn backup_command_respects_a_lock_from_another_process() {
    for (backend, _) in mw_db::testing::all_backends().await {
        if backend != "sqlite" {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        create_admin_on(data, "user");
        let file = std::fs::File::create(data.join("backup.lock")).unwrap();
        file.try_lock().unwrap();
        let output = run_on(data, &["backup".as_ref()], "");
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains("Копия уже делается"));
        assert!(!data.join("backups").exists());
        drop(file);
        backup_on(data);
    }
}

async fn migration_count(file: &std::path::Path) -> i64 {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let db = mw_db::backup::open_copy(file).await.unwrap();
    let count = db
        .query_one_raw(Statement::from_string(
            DbBackend::Sqlite,
            "SELECT COUNT(*) FROM seaql_migrations",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index(0)
        .unwrap();
    db.close().await.unwrap();
    count
}

#[tokio::test(flavor = "multi_thread")]
async fn backup_does_not_upgrade_the_database() {
    for (backend, _) in mw_db::testing::all_backends().await {
        if backend != "sqlite" {
            // Команда backup работает только с файловой SQLite.
            continue;
        }
        // Перед складским каталогом и до появления таблицы вложений.
        for steps in [50, 5] {
            let dir = tempfile::tempdir().unwrap();
            let data = &dir.path().join("data");
            std::fs::create_dir(data).unwrap();
            let live = data.join("mywork.db");
            let db = mw_db::connect(&mw_db::sqlite_url(&live)).await.unwrap();
            mw_db::migrate_up_to(&db, steps).await.unwrap();
            assert_eq!(
                mw_db::health::probe(&db).await.unwrap(),
                mw_db::health::DatabaseProbe::Upgrade
            );
            db.close().await.unwrap();
            let copies = dir.path().join("external");
            std::fs::create_dir(&copies).unwrap();
            std::fs::write(
                data.join(mw_core::backups::SETTINGS_FILE),
                serde_json::json!({"folder":copies}).to_string(),
            )
            .unwrap();
            let out = run_on(data, &["backup".as_ref()], "");
            assert_eq!(
                out.status.code(),
                Some(0),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let stdout = String::from_utf8_lossy(&out.stdout);
            let name = stdout
                .lines()
                .find_map(|line| line.strip_prefix("Копия сохранена: "))
                .unwrap();
            let copy = std::path::Path::new(name);
            let file = copy.join("mywork.db");
            assert_eq!(migration_count(&live).await, i64::from(steps));
            assert_eq!(migration_count(&file).await, i64::from(steps));
            assert!(copy.starts_with(&copies));
            assert!(stdout.contains("База создана прежней версией и не обновлялась"));
            let check = mw_db::backup::inspect_copy(&file).await.unwrap();
            assert!(check.intact && check.unknown_migrations.is_empty());
            let restore = run_on(data, &["restore".as_ref(), copy.as_os_str()], "");
            assert_eq!(
                restore.status.code(),
                Some(0),
                "{}",
                String::from_utf8_lossy(&restore.stderr)
            );
            let saved = safety_copies(data);
            assert_eq!(saved.len(), 1);
            assert_eq!(
                migration_count(&saved[0].join("mywork.db")).await,
                i64::from(steps)
            );
        }
    }
}

fn requested_at() -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 10)
        .unwrap()
        .and_hms_opt(12, 30, 0)
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn workfiles_are_optional_in_the_backup_command() {
    for (backend, _) in mw_db::testing::all_backends().await {
        if backend != "sqlite" {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        create_admin_on(&data, "first");
        let rel = "attachments/workfiles/4/5/board.brd";
        std::fs::create_dir_all(data.join(rel).parent().unwrap()).unwrap();
        std::fs::write(data.join(rel), b"board").unwrap();
        let out = run_on(
            &data,
            &["backup".as_ref(), "--include-workfiles".as_ref()],
            "",
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let full = std::fs::read_dir(data.join("backups"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(std::fs::read(full.join(rel)).unwrap(), b"board");
        assert!(!backup_on(&data).join(rel).exists());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn backup_and_restore_commands_bring_the_data_back() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    create_admin_on(&data, "first");
    let copy = backup_on(&data);

    create_admin_on(&data, "second");
    assert_eq!(logins(&data).await, ["first", "second"]);
    let output = run_on(&data, &["restore".as_ref(), copy.as_os_str()], "");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{stdout} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.contains("Данные восстановлены из копии от "),
        "{stdout}"
    );
    assert!(stdout.contains("Прежние данные: "), "{stdout}");
    assert_eq!(logins(&data).await, ["first"]);
}

#[test]
fn restore_refuses_a_folder_without_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let empty = dir.path().join("пусто");
    std::fs::create_dir_all(&empty).unwrap();
    let output = run_on(&data, &["restore".as_ref(), empty.as_os_str()], "");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(0));
    assert!(stderr.contains("Такой копии нет"), "{stderr}");
}

/// Даже если прежняя копия уже подготовлена, неверный новый путь не должен запускать замену данных.
#[tokio::test(flavor = "multi_thread")]
async fn restore_checks_the_new_copy_before_finishing_a_pending_one() {
    for (backend, _) in mw_db::testing::all_backends().await {
        if backend != "sqlite" {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        create_admin_on(&data, "first");
        let copy = backup_on(&data);
        create_admin_on(&data, "second");
        mw_core::backups::schedule_restore(&data, &copy, requested_at(), "Тест")
            .await
            .unwrap();
        let marker = data.join(mw_core::backups::RESTORE_MARKER);
        let request = std::fs::read(&marker).unwrap();
        let before = std::fs::read(data.join("mywork.db")).unwrap();
        let broken = dir.path().join("broken");
        std::fs::create_dir(&broken).unwrap();
        std::fs::copy(
            copy.join("mywork-backup.json"),
            broken.join("mywork-backup.json"),
        )
        .unwrap();
        std::fs::write(broken.join("mywork.db"), b"broken").unwrap();
        for path in [dir.path().join("missing"), broken] {
            let output = run_on(&data, &["restore".as_ref(), path.as_os_str()], "");
            assert_ne!(output.status.code(), Some(0));
            assert!(safety_copies(&data).is_empty());
            assert_eq!(std::fs::read(&marker).unwrap(), request);
            assert_eq!(std::fs::read(data.join("mywork.db")).unwrap(), before);
        }
        let output = run_on(&copy, &["restore".as_ref(), copy.as_os_str()], "");
        assert_ne!(output.status.code(), Some(0));
        assert!(!copy.join(mw_server::lock::LOCK_FILE).exists());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_do_not_recreate_a_missing_database() {
    for (backend, _) in mw_db::testing::all_backends().await {
        if backend != "sqlite" {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let config = mw_server::Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            data_dir: data.to_owned(),
            timezone: Some("UTC".into()),
            database_url: None,
            ui_dir: None,
            render_worker: None,
        };
        mw_server::Server::start(&config)
            .await
            .unwrap()
            .serve(async {})
            .await
            .unwrap();
        std::fs::rename(data.join("mywork.db"), data.join("saved.db")).unwrap();
        let old = tempfile::tempdir().unwrap();
        let commands: [&[&std::ffi::OsStr]; 3] = [
            &["backup".as_ref()],
            &["create-admin".as_ref(), "--login".as_ref(), "boss".as_ref()],
            &["import-legacy".as_ref(), old.path().as_os_str()],
        ];
        for args in commands {
            let output = run_on(data, args, "test-password-1\n");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !data.join("mywork.db").exists(),
                "Команда {args:?} создала пустую базу"
            );
            assert_eq!(output.status.code(), Some(1), "{stderr}");
            assert!(
                stderr.contains("Рабочая база MyWork не найдена"),
                "{stderr}"
            );
        }
        assert!(mw_server::Server::start(&config).await.is_err());
        assert!(!data.join("mywork.db").exists());
        let mark = data.join("mywork-health.json");
        std::fs::write(&mark, "{").unwrap();
        let output = run_on(data, commands[1], "test-password-1\n");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("Не удалось определить итог прошлого запуска")
        );
        assert!(!data.join("mywork.db").exists());
        std::fs::write(&mark, br#"{"expected":false}"#).unwrap();
        create_admin_on(data, "first");
    }
}

#[tokio::test]
async fn backup_refuses_a_data_folder_without_a_database() {
    for (backend, _) in mw_db::testing::all_backends().await {
        if backend != "sqlite" {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("missing");
        let output = run_on(&data, &["backup".as_ref()], "");
        assert!(!data.exists(), "Команда backup создала пустую папку данных");
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains("Рабочая база MyWork не найдена"));
    }
}

#[tokio::test]
async fn backup_warns_before_using_an_explicit_archived_database() {
    for (backend, _) in mw_db::testing::all_backends().await {
        if backend != "sqlite" {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        create_admin_on(data, "first");
        std::fs::write(
            data.join("vps.json"),
            br#"{"transfer":true,"phase":"Active"}"#,
        )
        .unwrap();
        let output = run_on(data, &["backup".as_ref()], "");
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("архивная"));
        assert!(String::from_utf8_lossy(&output.stdout).contains("Копия сохранена"));
    }
}

const UNFINISHED: &str =
    "Восстановление данных не закончено — запустите программу, она его продолжит";

/// Пока восстановление не закончено (`restore.json`), команды, открывающие базу папки данных, отказывают:
/// шаг 2 мог уже перенести базу, и подключение создало бы на её месте пустую.
#[tokio::test(flavor = "multi_thread")]
async fn commands_refuse_while_a_restore_is_unfinished() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let old = tempfile::tempdir().unwrap();
    create_admin_on(&data, "first");
    let copy = backup_on(&data);
    mw_core::backups::schedule_restore(&data, &copy, requested_at(), "Тест")
        .await
        .unwrap();
    // Шаг 2 перенёс базу и оборвался.
    std::fs::rename(data.join("mywork.db"), dir.path().join("moved.db")).unwrap();
    let commands: [&[&std::ffi::OsStr]; 3] = [
        &["create-admin".as_ref(), "--login".as_ref(), "boss".as_ref()],
        &["backup".as_ref()],
        &["import-legacy".as_ref(), old.path().as_os_str()],
    ];
    for args in commands {
        let output = run_on(&data, args, "test-password-1\n");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(stderr.contains(UNFINISHED), "{args:?}: {stderr}");
        assert!(
            !data.join("mywork.db").exists(),
            "{args:?}: пустая база не создана"
        );
    }
    assert!(data.join(mw_core::backups::RESTORE_MARKER).exists());
}

/// Оставшийся шаг восстановления защищает рабочую папку и при потере основной отметки.
#[test]
fn commands_do_not_open_an_empty_database_after_the_restore_marker_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let staging = data.join(mw_core::backups::RESTORE_STAGING);
    std::fs::create_dir(&staging).unwrap();
    let phase = staging.join("phase.json");
    std::fs::write(&phase, b"{").unwrap();
    let commands: [&[&std::ffi::OsStr]; 3] = [
        &["serve".as_ref()],
        &["backup".as_ref()],
        &["restore".as_ref(), dir.path().as_os_str()],
    ];
    for args in commands {
        let output = run_on(data, args, "");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(stderr.contains("restore.json"), "{args:?}: {stderr}");
        assert!(!data.join("mywork.db").exists(), "{args:?}");
        assert!(phase.is_file(), "{args:?}");
    }
}

/// Папки страховочных копий в папке копий по умолчанию.
fn safety_copies(data: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(data.join("backups")).unwrap() {
        let path = entry.unwrap().path();
        let Ok(bytes) = std::fs::read(path.join("mywork-backup.json")) else {
            continue;
        };
        let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        if manifest["kind"] == "before_restore" {
            out.push(path);
        }
    }
    out
}

/// Прежнее восстановление оборвалось после шага 2: `restore` сначала доводит его, и прежние данные не
/// расходятся по двум страховочным копиям (вторая — без базы).
#[tokio::test(flavor = "multi_thread")]
async fn restore_finishes_an_unfinished_restore_first() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    create_admin_on(&data, "first");
    let copy = backup_on(&data);
    create_admin_on(&data, "second");
    mw_core::backups::schedule_restore(&data, &copy, requested_at(), "Тест")
        .await
        .unwrap();
    assert!(
        mw_core::backups::apply_pending_restore_until(
            &data,
            mw_core::backups::RestoreStop::AfterMovedAside
        )
        .await
        .is_err()
    );
    assert!(!data.join("mywork.db").exists());

    let output = run_on(&data, &["restore".as_ref(), copy.as_os_str()], "");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{stdout} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let safety = safety_copies(&data);
    assert_eq!(safety.len(), 2, "{safety:?}");
    for dir in &safety {
        assert!(dir.join("mywork.db").is_file(), "{}", dir.display());
    }
    assert_eq!(logins(&data).await, ["first"]);
    assert!(
        stdout.contains("Прежнее восстановление закончено"),
        "{stdout}"
    );
    assert!(!data.join(mw_core::backups::RESTORE_MARKER).exists());
}

/// Прежнее восстановление не доводится (базы нет ни на месте, ни в подготовке): `restore` выводит ошибку,
/// выходит с ненулевым кодом и нового восстановления не начинает.
#[tokio::test(flavor = "multi_thread")]
async fn restore_stops_when_the_unfinished_restore_fails() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    create_admin_on(&data, "first");
    let copy = backup_on(&data);
    mw_core::backups::schedule_restore(&data, &copy, requested_at(), "Тест")
        .await
        .unwrap();
    assert!(
        mw_core::backups::apply_pending_restore_until(
            &data,
            mw_core::backups::RestoreStop::AfterMovedAside
        )
        .await
        .is_err()
    );
    std::fs::remove_file(
        data.join(mw_core::backups::RESTORE_STAGING)
            .join("mywork.db"),
    )
    .unwrap();
    let output = run_on(&data, &["restore".as_ref(), copy.as_os_str()], "");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("Прежнее восстановление не закончено"),
        "{stderr}"
    );
    assert_eq!(safety_copies(&data).len(), 1);
    assert!(!data.join("mywork.db").exists());
    assert!(data.join(mw_core::backups::RESTORE_MARKER).exists());
}
