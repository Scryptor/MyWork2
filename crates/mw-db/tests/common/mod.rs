use sea_orm::{DbErr, RuntimeErr};
use sqlx::error::ErrorKind;

/// Оба драйвера сообщают вид нарушенного ограничения независимо от языка сообщений БД.
#[track_caller]
pub fn assert_constraint<T>(backend: &str, expected: ErrorKind, result: Result<T, DbErr>) {
    let Err(error) = result else {
        panic!("{backend}: запись прошла, ожидалось {expected:?}");
    };
    let actual = match &error {
        DbErr::Query(RuntimeErr::SqlxError(e)) | DbErr::Exec(RuntimeErr::SqlxError(e)) => {
            e.as_database_error().map(|db| db.kind())
        }
        _ => None,
    };
    assert_eq!(actual, Some(expected), "{backend}: {error}");
}
