//! Прикладной слой MyWork2: бизнес-правила поверх `mw-db`. Все операции — методы `Core`.

mod actor;
mod assignments;
pub mod attachments;
mod audit;
mod auth;
pub mod backups;
mod cash;
mod checklists;
mod clients;
mod clients_merge;
mod clock;
mod context_menus;
mod core;
mod dictionaries;
mod dictionaries_rewrite;
mod dictionaries_stock;
mod diff;
mod document_templates;
pub mod documents;
mod error;
mod export;
mod gate;
pub mod health;
mod import;
pub mod labels;
mod legacy_templates;
mod master_rates;
mod mobile;
mod money_text;
mod orders;
mod page;
mod patch;
mod reports;
mod search_index;
mod service_points;
mod settings;
mod setup;
mod sql;
mod statuses;
mod stock;
pub mod support;
mod tac;
mod transfer;
pub use transfer::{TransferReport, VerifiedTransfer};
mod usage;

pub use actor::Actor;
pub use assignments::{
    Assignment, AssignmentFilter, AssignmentMark, AssignmentNotice, AssignmentNoticeUpdate,
    AssignmentPeriod, AssignmentPerson, AssignmentScope, AssignmentStep, NewAssignment,
};
pub use attachments::diagnostics::*;
pub use attachments::{Attachment, AttachmentFile, AttachmentKind, AttachmentVariant, FirmLogo};
pub use audit::{AuditEntry, AuditFilter};
pub use auth::{
    LAST_SEEN_THROTTLE_SECS, MAX_CONCURRENT_PASSWORD_HASHES, MIN_PASSWORD_CHARS, MasterUser,
    MergeUsers, NewRole, NewUser, PasswordScheme, Role, RolePatch, SESSION_IDLE_DAYS, Session,
    User, UserPatch, hash_password, legacy_sha1_hex, verify_password,
};
pub use backups::{
    BackupCopy, BackupJob, BackupKind, BackupLegacyChoice, BackupLegacySettings, BackupOverview,
    BackupRestorePending, BackupRestoreRequest, BackupRestoreResult, BackupSettings,
    BackupSettingsPatch,
};
pub use cash::{
    CashBook, CashCommand, CashFilter, CashGroup, CashLine, CashOpening, CashOpeningQuery,
    CashOperation, CashPosted, CashShift, CashTotals, LegacyCashDecision, LegacyCashItem,
    LegacyCashPoint, LegacyCashQuery, LegacyCashReview, WarrantyPayment, WarrantyRefund,
};
pub use checklists::{
    Checklist, ChecklistDevice, ChecklistItem, ChecklistOutline, ChecklistPhoto, ChecklistPosition,
    ChecklistResult, ChecklistSide, ChecklistStamp, ChecklistStatus, ChecklistTemplate,
    ChecklistTemplateUsage, ChecklistTemplates,
};
pub use clients::{
    Client, ClientFilter, ClientListItem, ClientPatch, ClientPhone, ClientSort, ClientSortField,
    ClientSuggestionField, MAX_CLIENT_PHONES, NewClient,
};
pub use clients_merge::{MAX_MERGE_SOURCES, MAX_SIMILAR_CLIENTS, MergeClients, VersionedId};
pub use clock::{Clock, FixedClock, SystemClock};
pub use context_menus::ContextMenuPreferences;
pub use core::Core;
pub use dictionaries::{
    DictionaryItem, DictionaryItemPatch, DictionaryMerge, DictionaryRename, RewriteResult,
};
pub use dictionaries_stock::{DictionaryStockMatch, DictionaryStockPreview};
pub use document_templates::{
    DocumentField, DocumentTemplate, DocumentTemplateInfo, DocumentTermsInfo, TemplatePreset,
    TemplateSave,
};
pub use error::CoreError;
pub use export::contacts::ContactsFormat;
pub use export::{EXPORT_ROWS_MAX, ExportFile};
pub use import::{
    DatabaseKind, ExtraCostsChange, ImportBundle, ImportMode, ImportSummary, ImportTarget,
    ImportedClient, ImportedHistory, ImportedLegacyRow, ImportedOrder, ImportedOrderPart,
    ImportedSettings, ImportedStock, ImportedStockItem, ImportedUser, LegacyImportMode,
    LegacyImportRecord, LegacyOrderCosts, LegacySourceRow, LegacyStockSource, LegacyStockState,
    LegacyTarget, StockImport, StockImportSummary,
};
pub use legacy_templates::LegacyTemplate;
pub use master_rates::{MasterRate, MasterRateChange, MasterRateHistory};
pub use mobile::{
    MobileCamera, MobileCode, MobileLogin, MobileTarget, MobileTicket, MobileTicketStatus,
    MobileUpload,
};
pub use mw_domain::issue::NoRepairOutcome;
pub use mw_domain::serial::SerialKind;
#[cfg(feature = "testing")]
pub use orders::LegacyWarrantyCase;
pub use orders::{
    BuyoutRequest, ClientPartInfo, ClientRef, DeviceAction, DeviceChange, DeviceFilter,
    DeviceHistory, DeviceReference, DeviceSelection, DeviceSerialMatch, DeviceSummary, DeviceVisit,
    DeviceVisitDetails, DeviceWarranty, HandoffActor, HandoffKind, HandoffPerson, HandoffStamp,
    IssueDecision, IssueRequest, IssueSettlement, IssuedFilter, NewOrder, NewOrderComment,
    NewOrderPayment, NewWarrantyCase, Order, OrderComment, OrderFilter, OrderListDetails,
    OrderListItem, OrderPatch, OrderPayment, OrderPayments, OrderSettlement, OrderSort,
    OrderSortField, OrderStatusLink, OrderSummary, OrderValueField, OrderWarrantyCase,
    PaymentStatus, PaymentStatusRequest, SettlementAction, SettlementRequest, StatusChange,
    StatusCount, StatusDatePatch, StatusVisibilityPatch, WarrantyDecision, WithoutRepair,
};
pub use page::{Page, PageRequest};
pub use reports::{
    ClientDebt, DebtOrder, DebtReport, FinanceChange, FinanceCost, FinanceHistory, FinanceMode,
    FinanceParticipant, FinancePayout, FinancePeriod, FinanceReserve, FinanceRule, HandoffFilter,
    HandoffReport, HandoffRow, HandoffSelection, HandoffSide, HandoffSummary, MoveItem, MoveRoute,
    MovesFilter, MovesReport, OrderFinance, OrderReport, OrderReportDetails, OrderReportGroup,
    ReceiptDay, ReceiptTotals, ReceiptsReport, ReportDetailRow, ReportFilter, ReportGroupBy,
    ReportPoint, ReportStep, ReportTotals, ReviewOrder, StockReport, StockReportFilter,
    StockReportRow, StockReportTotals,
};
pub use search_index::{ReindexStats, SEARCH_INDEX_COMPATIBLE, SEARCH_INDEX_VERSION};
pub use service_points::{ServicePoint, ServicePointPatch};
pub use settings::{AppSettings, SettingsPatch, TermsGuard};
pub use setup::SetupRequest;
pub use statuses::{NewStatus, Status, StatusPatch};
pub use stock::{
    NewOrderPart, NewStockCategory, NewStockItem, NewStockRack, OrderPart, OrderParts,
    StockBalance, StockBalanceUpdate, StockCategories, StockCategory, StockCategoryPatch,
    StockCell, StockCellRef, StockCompatibleDevice, StockDistribution, StockDistributionGroup,
    StockDistributionItem, StockDistributionRequest, StockDistributionTarget, StockEntryCommand,
    StockEntryPurchase, StockEntryResult, StockFilter, StockItem, StockItemPatch, StockItemRef,
    StockListing, StockLoadAction, StockLoadBatch, StockLoadBatchRow, StockLoadCategoryChoice,
    StockLoadCell, StockLoadChoice, StockLoadExisting, StockLoadField, StockLoadInput,
    StockLoadIssue, StockLoadItemChoice, StockLoadItemMatch, StockLoadItemMatches,
    StockLoadOfferChoice, StockLoadOfferMatch, StockLoadOfferMatches, StockLoadOptions,
    StockLoadPreview, StockLoadResult, StockLoadResultRow, StockLoadReview, StockLoadRow,
    StockLoadStatus, StockLoadSummary, StockLot, StockMove, StockOffer, StockOfferLink,
    StockOfferLinkState, StockOfferPage, StockOfferPatch, StockOfferQuery, StockOfferRef,
    StockOpenReturn, StockOperation, StockOperationCommand, StockOriginalText, StockPayment,
    StockPlace, StockPointAssignment, StockPut, StockRack, StockRackPatch, StockSort,
    StockSortField, StockSourceCell, StockSourceCellKind, StockSourceDelimiter,
    StockSourceEncoding, StockSourceFormat, StockSourceOptions, StockSourceRow, StockSourceTable,
    StockSummary, StockTransfer,
};
pub use tac::{TacDevice, TacQuery, TacResult, TacSource};
pub use usage::{CatalogUsage, FrequentWorksQuery};

pub(crate) use audit::{EditVia, NewAuditEntry, write_audit};
