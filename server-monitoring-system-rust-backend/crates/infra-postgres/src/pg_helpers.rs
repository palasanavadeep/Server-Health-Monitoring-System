use domain::DomainError;
use uuid::Uuid;

pub(crate) fn parse_uuid(id: &str, label: &str) -> Result<Uuid, DomainError> {
    Uuid::parse_str(id).map_err(|_| DomainError::bad_request(format!("Invalid {label} ID format")))
}

pub(crate) fn map_pg_err(
    err: sqlx::Error,
    conflict_msg: &str,
    super_admin_constraint_msg: Option<&str>,
) -> DomainError {
    if let Some(db_err) = err.as_database_error() {
        if db_err.code().as_deref() == Some("23505") {
            if let (Some(msg), Some(constraint)) =
                (super_admin_constraint_msg, db_err.constraint())
            {
                if constraint == "uniq_single_super_admin" {
                    return DomainError::bad_request(msg);
                }
            }
            return DomainError::conflict(conflict_msg);
        }
    }
    DomainError::storage(err.to_string())
}
