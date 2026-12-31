//! Миграции схемы. Строятся построителем SeaQuery, поэтому одинаково работают на SQLite и PostgreSQL.

use sea_orm::{DatabaseConnection, DbErr};
use sea_orm_migration::prelude::*;

mod m20261111_000001_init;
mod m20261112_000001_legacy_import;
mod m20261112_000002_warranty_dictionary;
mod m20261112_000003_default_warranty_text;
mod m20261116_000001_order_keys;
mod m20261117_000001_attachments;
mod m20261119_000001_dictionary_archive;
mod m20261120_000001_user_sign_in_and_master;
mod m20261120_000002_builtin_roles;
mod m20261120_000003_order_master_user;
mod m20261120_000004_masters_to_users;

mod m20261121_000001_order_comments;
mod m20261123_000001_document_templates;
mod m20261124_000001_stock;
mod m20261124_000002_stock_data;
mod m20261124_000003_device_pattern;
mod m20261125_000001_firm_links;
mod m20261125_000002_orders_issued_at_index;
mod m20261125_000003_data_export_permission;
mod m20261125_000004_stock_places;
mod m20261126_000001_order_payments;
mod m20261126_000002_order_payments_from_prepayment;
mod m20261205_000001_assignments;
mod m20261205_000002_assignment_permissions;
mod m20261206_000001_client_phone_prefix;
mod m20261212_000001_order_catalogs;
mod m20261212_000002_order_catalog_data;
mod m20261212_000003_price_adjustments;
mod m20261212_000004_cash;
mod m20261212_000005_point_details;
mod m20261212_000006_order_locations;
mod m20261212_000007_order_status_tokens;
mod m20261212_000008_returned_part_requests;
mod m20261212_000009_client_files;
mod m20261212_000010_order_handoffs;
mod m20261213_000001_order_master_assign;
mod m20261213_000002_stock_categories;
mod m20261213_000003_stock_balances;
mod m20261214_000001_payment_requests;
mod m20261214_000002_legacy_issues;
mod m20261214_000003_order_settlements;
mod m20261215_000001_checklists;
mod m20261215_000002_order_event_times;
mod m20261215_000003_devices;
mod m20261215_000004_master_rates;
mod m20261216_000001_client_part;
mod m20261216_000001_stock_compatibility;
mod m20261216_000002_partner_order_number;
mod m20261217_000001_cash_ledger;
mod m20261219_000001_stock_operations;
mod m20261219_000002_stock_catalog;
mod m20261220_001105_audit_log_action_at;
mod m20261222_000001_client_phone_country;
mod m20261223_000001_diagnostics;
mod m20261226_000001_warranty_refund;
mod m20261227_000001_act_terms;
mod m20261228_000001_hidden_statuses;
mod m20261228_000002_serial_kind;
mod m20261229_000001_labels;
mod m20261229_000002_label_permissions;
mod m20261229_000003_label_defaults;
mod m20261231_000001_system_label_printers;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261111_000001_init::Migration),
            Box::new(m20261112_000001_legacy_import::Migration),
            Box::new(m20261112_000002_warranty_dictionary::Migration),
            Box::new(m20261112_000003_default_warranty_text::Migration),
            Box::new(m20261116_000001_order_keys::Migration),
            Box::new(m20261117_000001_attachments::Migration),
            Box::new(m20261119_000001_dictionary_archive::Migration),
            Box::new(m20261120_000001_user_sign_in_and_master::Migration),
            Box::new(m20261120_000002_builtin_roles::Migration),
            Box::new(m20261120_000003_order_master_user::Migration),
            Box::new(m20261120_000004_masters_to_users::Migration),
            Box::new(m20261121_000001_order_comments::Migration),
            Box::new(m20261123_000001_document_templates::Migration),
            Box::new(m20261124_000001_stock::Migration),
            Box::new(m20261124_000002_stock_data::Migration),
            Box::new(m20261124_000003_device_pattern::Migration),
            Box::new(m20261125_000001_firm_links::Migration),
            Box::new(m20261125_000002_orders_issued_at_index::Migration),
            Box::new(m20261125_000003_data_export_permission::Migration),
            Box::new(m20261125_000004_stock_places::Migration),
            Box::new(m20261126_000001_order_payments::Migration),
            Box::new(m20261126_000002_order_payments_from_prepayment::Migration),
            Box::new(m20261205_000001_assignments::Migration),
            Box::new(m20261205_000002_assignment_permissions::Migration),
            Box::new(m20261206_000001_client_phone_prefix::Migration),
            Box::new(m20261212_000001_order_catalogs::Migration),
            Box::new(m20261212_000002_order_catalog_data::Migration),
            Box::new(m20261212_000003_price_adjustments::Migration),
            Box::new(m20261212_000004_cash::Migration),
            Box::new(m20261212_000005_point_details::Migration),
            Box::new(m20261212_000006_order_locations::Migration),
            Box::new(m20261212_000007_order_status_tokens::Migration),
            Box::new(m20261212_000008_returned_part_requests::Migration),
            Box::new(m20261212_000009_client_files::Migration),
            Box::new(m20261212_000010_order_handoffs::Migration),
            Box::new(m20261213_000001_order_master_assign::Migration),
            Box::new(m20261213_000002_stock_categories::Migration),
            Box::new(m20261213_000003_stock_balances::Migration),
            Box::new(m20261214_000001_payment_requests::Migration),
            Box::new(m20261214_000002_legacy_issues::Migration),
            Box::new(m20261214_000003_order_settlements::Migration),
            Box::new(m20261215_000001_checklists::Migration),
            Box::new(m20261215_000002_order_event_times::Migration),
            Box::new(m20261215_000003_devices::Migration),
            Box::new(m20261215_000004_master_rates::Migration),
            Box::new(m20261216_000001_client_part::Migration),
            Box::new(m20261216_000002_partner_order_number::Migration),
            Box::new(m20261216_000001_stock_compatibility::Migration),
            Box::new(m20261217_000001_cash_ledger::Migration),
            Box::new(m20261219_000001_stock_operations::Migration),
            Box::new(m20261219_000002_stock_catalog::Migration),
            Box::new(m20261220_001105_audit_log_action_at::Migration),
            Box::new(m20261222_000001_client_phone_country::Migration),
            Box::new(m20261223_000001_diagnostics::Migration),
            Box::new(m20261226_000001_warranty_refund::Migration),
            Box::new(m20261227_000001_act_terms::Migration),
            Box::new(m20261228_000001_hidden_statuses::Migration),
            Box::new(m20261228_000002_serial_kind::Migration),
            Box::new(m20261229_000001_labels::Migration),
            Box::new(m20261229_000002_label_permissions::Migration),
            Box::new(m20261229_000003_label_defaults::Migration),
            Box::new(m20261231_000001_system_label_printers::Migration),
        ]
    }
}

/// Применяет только первые `steps` миграций (для тестов переноса данных).
pub async fn migrate_up_to(db: &DatabaseConnection, steps: u32) -> Result<(), DbErr> {
    Migrator::up(db, Some(steps)).await
}

/// Применяет все миграции; повторный вызов ничего не делает.
pub async fn migrate(db: &DatabaseConnection) -> Result<(), DbErr> {
    Migrator::up(db, None).await
}
