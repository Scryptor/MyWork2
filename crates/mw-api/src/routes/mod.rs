//! Маршруты API; каждый раздел добавляет свои `routes!(…)`.

use axum::extract::DefaultBodyLimit;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::state::AppState;

mod assignments;
mod attachments;
mod audit;
mod auth;
mod backups;
mod cash;
mod catalogs;
mod clients;
mod context_menus;
mod devices;
mod diagnostics;
mod document_templates;
mod documents;
mod exports;
pub(crate) mod folders;
mod headers;
pub(crate) mod labels;
mod legacy_import;
mod logo;
mod meta;
mod mobile;
pub(crate) mod order_events;
mod order_payments;
mod orders;
mod reports;
mod setup;
mod stock;
mod stock_balances;
mod stock_catalog;
mod stock_categories;
mod stock_load;
mod stock_map;
mod stock_operations;
mod users;

/// Все маршруты API.
///
/// Разделы собираются отдельными функциями и сливаются по очереди: в отладочной сборке временные
/// значения `routes!(…)` не делят слоты стека, и одна функция со всеми маршрутами занимала больше
/// полумегабайта стека — на Windows (1 МБ у главного потока) сервер падал при запуске. Новые
/// маршруты — в свой раздел; размер держит тест `tests/stack.rs`.
pub(crate) fn api_routes() -> OpenApiRouter<AppState> {
    // В цикле всем разделам хватает одного слота для результата merge.
    // Храним только функции, чтобы и сами разделы строились по одному.
    const SECTIONS: &[fn() -> OpenApiRouter<AppState>] = &[
        file_routes,
        diagnostic_routes,
        folder_routes,
        meta_routes,
        mobile_routes,
        catalog_routes,
        assignment_routes,
        client_routes,
        stock_routes,
        stock_catalog_routes,
        stock_load_routes,
        stock_category_routes,
        stock_balance_routes,
        stock_operation_routes,
        stock_map_routes,
        order_list_routes,
        order_routes,
        device_routes,
        order_event_routes,
        order_payment_routes,
        document_routes,
        label_catalog_routes,
        label_upload_routes,
        label_job_routes,
        label_printer_routes,
        label_executor_routes,
        report_routes,
        cash_routes,
        export_routes,
        user_routes,
        legacy_import_routes,
        backup_routes,
    ];
    let mut api = OpenApiRouter::new();
    for section in SECTIONS {
        api = api.merge(section());
    }
    api
}

#[inline(never)]
fn folder_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(folders::client_folders))
        .routes(routes!(folders::files, folders::upload, folders::remove))
        .routes(routes!(folders::create_folder))
        .routes(routes!(folders::prepare_download, folders::download))
}

#[inline(never)]
fn mobile_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(mobile::issue_mobile_ticket))
        .routes(routes!(mobile::mobile_ticket_status))
        .routes(routes!(mobile::login_mobile))
        .routes(routes!(mobile::open_mobile_camera))
        .routes(routes!(mobile::revoke_mobile_ticket))
        .merge(
            OpenApiRouter::new()
                .routes(routes!(mobile::upload_mobile_photo))
                .layer(DefaultBodyLimit::max(attachments::UPLOAD_BODY_LIMIT)),
        )
}

/// Лимит архива относится только к импорту, для решения действует обычный лимит JSON.
#[inline(never)]
fn diagnostic_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(diagnostics::list_diagnostics))
        .routes(routes!(diagnostics::diagnostic_view))
        .routes(routes!(diagnostics::diagnostic_target))
        .routes(routes!(diagnostics::decide_diagnostic))
        .routes(routes!(diagnostics::diagnostic_original))
        .routes(routes!(diagnostics::diagnostic_series))
        .routes(routes!(diagnostics::diagnostic_comparison))
        .merge(
            OpenApiRouter::new()
                .routes(routes!(diagnostics::import_diagnostic))
                .layer(DefaultBodyLimit::max(mw_core::MAX_DIAGNOSTIC_BYTES)),
        )
}

/// Вложения, черновики, фото склада и логотип; загрузки — со своим пределом тела.
#[inline(never)]
fn file_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .merge(
            OpenApiRouter::new()
                .routes(routes!(
                    attachments::list_order_attachments,
                    attachments::upload_order_attachment
                ))
                .routes(routes!(
                    attachments::list_client_attachments,
                    attachments::upload_client_attachment
                ))
                .routes(routes!(
                    attachments::list_draft_attachments,
                    attachments::upload_draft_attachment
                ))
                .routes(routes!(stock::upload_stock_photo))
                .layer(DefaultBodyLimit::max(attachments::UPLOAD_BODY_LIMIT)),
        )
        .merge(
            OpenApiRouter::new()
                .routes(routes!(logo::put_logo))
                .layer(DefaultBodyLimit::max(logo::LOGO_BODY_LIMIT)),
        )
        .routes(routes!(logo::get_logo, logo::delete_logo))
        .routes(routes!(logo::get_logo_info))
        .routes(routes!(attachments::discard_draft))
        .routes(routes!(attachments::attachment_file))
        .routes(routes!(attachments::attachment_thumb))
        .routes(routes!(
            attachments::update_attachment,
            attachments::delete_attachment
        ))
}

#[inline(never)]
fn stock_catalog_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(stock_catalog::list_stock_offers))
        .routes(routes!(stock_catalog::stock_suppliers))
        .routes(routes!(stock_catalog::update_stock_offer))
        .routes(routes!(stock_catalog::set_stock_offer_link))
        .routes(routes!(stock_catalog::create_stock_entry))
}

#[inline(never)]
fn stock_load_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .merge(
            OpenApiRouter::new()
                .routes(routes!(stock_load::read_stock_source))
                .layer(DefaultBodyLimit::max(stock_load::SOURCE_LIMIT)),
        )
        .merge(
            OpenApiRouter::new()
                .routes(routes!(stock_load::preview_stock_load))
                .layer(DefaultBodyLimit::max(stock_load::PREVIEW_LIMIT)),
        )
        .routes(routes!(stock_load::apply_stock_load))
}

/// Сведения о сервере, документ API, первичная настройка и вход.
#[inline(never)]
fn meta_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(meta::server_info))
        .routes(routes!(meta::vps_access))
        .routes(routes!(crate::support::diagnostics))
        .routes(routes!(meta::openapi_json))
        .routes(routes!(meta::about))
        .routes(routes!(setup::run_setup))
        .routes(routes!(auth::login))
        .routes(routes!(auth::logout))
        .routes(routes!(auth::me))
        .routes(routes!(auth::change_password))
        .routes(routes!(
            context_menus::context_menu_preferences,
            context_menus::save_context_menu_preferences
        ))
}

/// Настройки, статусы, справочники и точки приёма.
#[inline(never)]
fn catalog_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(catalogs::get_settings))
        .merge(
            // 20 ссылок со значками по 48 КиБ в base64 занимают до 1,25 МиБ без прочих полей.
            OpenApiRouter::new()
                .routes(routes!(catalogs::update_settings))
                .layer(DefaultBodyLimit::max(2 << 20)),
        )
        .routes(routes!(
            catalogs::master_rates,
            catalogs::change_master_rate
        ))
        .routes(routes!(
            catalogs::checklist_templates,
            catalogs::save_checklist_templates
        ))
        .routes(routes!(catalogs::checklist_template_usage))
        .routes(routes!(catalogs::list_statuses, catalogs::create_status))
        .routes(routes!(catalogs::update_status))
        .routes(routes!(catalogs::reorder_statuses))
        .routes(routes!(catalogs::status_usage))
        .routes(routes!(catalogs::dictionary_usage))
        .routes(routes!(catalogs::service_point_usage))
        .routes(routes!(
            catalogs::list_dictionary,
            catalogs::add_dictionary_item
        ))
        .routes(routes!(catalogs::reorder_dictionary))
        .routes(routes!(catalogs::merge_dictionary_items))
        .routes(routes!(catalogs::dictionary_stock_preview))
        .routes(routes!(catalogs::rename_dictionary_item))
        .routes(routes!(
            catalogs::update_dictionary_item,
            catalogs::delete_dictionary_item
        ))
        .routes(routes!(
            catalogs::list_service_points,
            catalogs::create_service_point
        ))
        .routes(routes!(catalogs::update_service_point))
        .routes(routes!(catalogs::reorder_service_points))
}

/// Поручения сотрудников и закреплённое объявление смены.
#[inline(never)]
fn assignment_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            assignments::list_assignments,
            assignments::create_assignment
        ))
        .routes(routes!(assignments::get_assignment))
        .routes(routes!(assignments::set_assignment_done))
        .routes(routes!(assignments::set_assignment_step))
        .routes(routes!(assignments::assignment_employees))
        .routes(routes!(
            assignments::assignment_notice,
            assignments::set_assignment_notice
        ))
}

/// Клиенты.
#[inline(never)]
fn client_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(clients::list_clients, clients::create_client))
        .routes(routes!(clients::clients_by_phone))
        .routes(routes!(clients::client_suggestions))
        .routes(routes!(clients::merge_clients))
        .routes(routes!(clients::similar_clients))
        .routes(routes!(clients::merged_client))
        .routes(routes!(clients::get_client, clients::update_client))
}

/// Склад.
#[inline(never)]
fn stock_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(stock::list_stock, stock::create_stock_item))
        .routes(routes!(stock::stock_summary))
        .routes(routes!(stock::stock_device_values))
        .routes(routes!(
            stock::get_stock_item,
            stock::update_stock_item,
            stock::delete_stock_item
        ))
        .routes(routes!(stock::stock_original_text))
        .routes(routes!(stock::restore_stock_item))
        .routes(routes!(stock::stock_item_history))
        .routes(routes!(stock::list_stock_photos))
}

/// Категории склада и распределение позиций.
#[inline(never)]
fn stock_category_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            stock_categories::list_stock_categories,
            stock_categories::create_stock_category
        ))
        .routes(routes!(
            stock_categories::update_stock_category,
            stock_categories::delete_stock_category
        ))
        .routes(routes!(
            stock_categories::stock_distribution,
            stock_categories::distribute_stock
        ))
}

#[inline(never)]
fn stock_operation_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(stock_operations::post_stock_operation))
        .routes(routes!(stock_operations::stock_returns))
        .routes(routes!(stock_operations::stock_report))
}

/// Остатки по точкам без кассовых проводок.
#[inline(never)]
fn stock_balance_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(stock_balances::save_stock_balance))
        .routes(routes!(stock_balances::transfer_stock))
        .routes(routes!(stock_balances::assign_stock_point))
}

#[inline(never)]
fn stock_map_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            stock_map::list_stock_racks,
            stock_map::create_stock_rack
        ))
        .routes(routes!(stock_map::reorder_stock_racks))
        .routes(routes!(
            stock_map::update_stock_rack,
            stock_map::delete_stock_rack
        ))
        .routes(routes!(stock_map::put_stock))
        .routes(routes!(stock_map::move_stock))
        .routes(routes!(stock_map::unplace_stock))
        .routes(routes!(stock_map::rack_stickers))
        .routes(routes!(stock_map::cell_sticker))
}

/// Аппараты и их история.
#[inline(never)]
fn device_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(devices::list_devices))
        .routes(routes!(devices::lookup_tac))
        .routes(routes!(devices::device_history, devices::change_device))
        .routes(routes!(devices::decide_warranty))
}

/// Список заказов. Описание фильтров OrderListQuery требует большого кадра стека.
#[inline(never)]
fn order_list_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(orders::list_orders, orders::create_order))
        .routes(routes!(orders::order_summary))
        .routes(routes!(orders::handoff_people))
        .routes(routes!(catalogs::frequent_works))
        .routes(routes!(orders::order_values))
        .routes(routes!(orders::orders_by_barcode))
        .routes(routes!(
            orders::set_next_order_number,
            orders::get_next_order_number
        ))
}

/// Отдельный заказ, его журнал, комментарии и запчасти.
#[inline(never)]
fn order_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            orders::get_order,
            orders::update_order,
            orders::delete_order
        ))
        .routes(routes!(orders::order_status_link))
        .routes(routes!(orders::change_order_status))
        .routes(routes!(orders::issue_order))
        .routes(routes!(orders::resolve_settlement))
        .routes(routes!(orders::order_history))
        .routes(routes!(orders::order_comments, orders::add_order_comment))
        .routes(routes!(orders::order_parts, orders::add_order_part))
        .routes(routes!(orders::return_order_part))
        .routes(routes!(orders::order_warranty_cases))
        .routes(routes!(orders::accept_warranty_case))
}

/// Подписка на приём заказов на другом рабочем месте.
#[inline(never)]
fn order_event_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(order_events::ticket, order_events::subscribe))
}

/// Платежи по заказу.
#[inline(never)]
fn order_payment_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            order_payments::order_payments,
            order_payments::add_order_payment
        ))
        .routes(routes!(order_payments::remove_order_payment))
        .routes(routes!(order_payments::order_payment_status))
}

#[inline(never)]
fn cash_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(cash::book, cash::post_cash))
        .routes(routes!(cash::opening))
        .routes(routes!(cash::legacy_review, cash::resolve_legacy))
        .routes(routes!(cash::book_xlsx))
        .routes(routes!(cash::warranty_refund))
}

/// Отчёты.
#[inline(never)]
fn report_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(reports::order_report))
        .routes(routes!(reports::preview_order_finance))
        .routes(routes!(reports::save_order_finance))
        .routes(routes!(reports::handoff_report))
        .routes(routes!(reports::handoff_details))
        .routes(routes!(reports::order_report_details))
        .routes(routes!(reports::order_report_xlsx))
        .routes(routes!(reports::moves_report))
        .routes(routes!(reports::receipts_report))
        .routes(routes!(reports::debt_report))
}

/// Выгрузки списков в Excel.
#[inline(never)]
fn export_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(exports::export_orders))
        .routes(routes!(exports::export_clients))
        .routes(routes!(exports::export_contacts))
}

/// Документы и шаблоны документов.
#[inline(never)]
fn document_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(documents::order_document))
        .routes(routes!(documents::checklist_document))
        .routes(routes!(documents::sample_document))
        .routes(routes!(documents::batch_document))
        .routes(routes!(document_templates::list_templates))
        .routes(routes!(
            document_templates::get_template,
            document_templates::save_template
        ))
        .routes(routes!(document_templates::legacy_template))
        .routes(routes!(document_templates::preview_template))
        .routes(routes!(document_templates::block_code))
        .routes(routes!(
            document_templates::export_template_file,
            document_templates::import_template_file
        ))
        .routes(routes!(document_templates::list_fields))
        .routes(routes!(document_templates::document_terms))
}

/// Пользователи, роли и журнал.
#[inline(never)]
fn user_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(users::list_users, users::create_user))
        .routes(routes!(users::merge_users))
        .routes(routes!(users::update_user))
        .routes(routes!(users::set_user_password))
        .routes(routes!(users::list_roles, users::create_role))
        .routes(routes!(users::update_role, users::delete_role))
        .routes(routes!(users::list_masters))
        .routes(routes!(audit::list_audit))
}

/// Импорт MyWork 2.
#[inline(never)]
fn legacy_import_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(legacy_import::check_legacy_folder))
        .routes(routes!(legacy_import::start_legacy_import))
        .routes(routes!(legacy_import::current_legacy_import))
        .routes(routes!(legacy_import::list_legacy_imports))
        .routes(routes!(legacy_import::get_legacy_import))
        .routes(routes!(
            legacy_import::legacy_stock_state,
            legacy_import::migrate_legacy_stock
        ))
}

/// Резервные копии.
#[inline(never)]
fn backup_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(backups::backup_overview, backups::start_backup))
        .routes(routes!(backups::update_backup_settings))
        .routes(routes!(backups::request_restore, backups::cancel_restore))
        .routes(routes!(backups::choose_legacy_backup))
        .routes(routes!(backups::delete_backup))
}

#[inline(never)]
fn label_catalog_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(labels::label_state, labels::enable_labels))
        .routes(routes!(labels::label_catalog))
        .routes(routes!(labels::label_icons))
        .routes(routes!(labels::label_example))
        .routes(routes!(labels::inspect_label_import))
        .routes(routes!(
            labels::label_templates,
            labels::save_label_template
        ))
        .routes(routes!(labels::delete_label_template))
        .routes(routes!(labels::label_rolls, labels::save_label_roll))
        .routes(routes!(labels::delete_label_roll))
}

#[inline(never)]
fn label_upload_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(labels::upload_label_image))
        .routes(routes!(labels::measure_label_photo))
        .layer(DefaultBodyLimit::max(mw_core::labels::LABEL_UPLOAD_BYTES))
}

#[inline(never)]
fn label_job_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            labels::label_image_bytes,
            labels::discard_label_image
        ))
        .routes(routes!(labels::preview_label))
        .routes(routes!(labels::label_preview_page))
        .routes(routes!(labels::submit_label))
        .routes(routes!(labels::label_history, labels::clear_label_history))
        .routes(routes!(labels::repeat_label))
        .routes(routes!(labels::cancel_label_job))
        .routes(routes!(labels::resume_label_job))
        .routes(routes!(labels::label_queue))
}

#[inline(never)]
fn label_printer_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(labels::label_printers, labels::save_label_printer))
        .routes(routes!(labels::delete_label_printer))
        .routes(routes!(labels::label_pair_ticket))
        .routes(routes!(labels::revoke_label_executor))
        .routes(routes!(labels::label_challenge))
        .routes(routes!(labels::local_label_printer))
        .routes(routes!(labels::confirm_label_inspection))
        .routes(routes!(labels::label_service_ticket))
}

#[inline(never)]
fn label_executor_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(labels::pair_label_executor))
        .routes(routes!(labels::label_executor_enabled))
        .routes(routes!(labels::label_heartbeat))
        .routes(routes!(labels::prove_label_presence))
        .routes(routes!(labels::reserve_label_job))
        .routes(routes!(labels::start_label_job))
        .routes(routes!(labels::finish_label_job))
        .routes(routes!(labels::begin_label_service))
        .routes(routes!(labels::finish_label_service))
}
