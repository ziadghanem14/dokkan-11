use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Company {
    pub id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Branch {
    pub id: Uuid,
    pub company_id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Warehouse {
    pub id: Uuid,
    pub company_id: Uuid,
    pub branch_id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewParty {
    pub kind: String,
    pub name: String,
    pub phone: Option<String>,
    pub tax_id: Option<String>,
    pub credit_limit: Option<Decimal>,
    pub credit_policy: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Party {
    pub id: Uuid,
    pub company_id: Uuid,
    pub kind: String,
    pub name: String,
    pub phone: Option<String>,
    pub tax_id: Option<String>,
    pub credit_limit: Option<Decimal>,
    pub credit_policy: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewItemUnit {
    pub name: String,
    pub factor_to_base: Decimal,
    pub barcode: Option<String>,
    pub selling_price: Option<Decimal>,
    pub is_base: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewItem {
    pub sku: String,
    pub name: String,
    pub base_unit_name: Option<String>,
    pub tax_rate_percent: Option<Decimal>,
    pub price_includes_tax: Option<bool>,
    pub track_stock: Option<bool>,
    #[serde(default)]
    pub min_stock: Option<Decimal>,
    #[serde(default)]
    pub category: String,
    pub units: Vec<NewItemUnit>,
}

/// Edit a party; kind (customer/supplier) is immutable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateParty {
    pub name: String,
    pub phone: Option<String>,
    pub tax_id: Option<String>,
    pub credit_limit: Option<Decimal>,
    pub credit_policy: Option<String>,
    #[serde(default = "default_true")]
    pub is_active: bool,
}

fn default_true() -> bool {
    true
}

/// One row of the shortages list: active tracked item at/below its
/// minimum stock level in a warehouse.
#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Shortage {
    pub item_id: Uuid,
    pub sku: String,
    pub name: String,
    pub base_unit_name: String,
    pub quantity: Decimal,
    pub min_stock: Decimal,
}

/// Edit an existing item. SKU and existing unit names/factors are
/// immutable (invoice history references them); name, tax settings,
/// unit barcodes/prices can change and new units can be added.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateItem {
    pub name: String,
    pub tax_rate_percent: Decimal,
    pub price_includes_tax: bool,
    pub track_stock: bool,
    #[serde(default = "default_true")]
    pub is_active: bool,
    #[serde(default)]
    pub min_stock: Decimal,
    #[serde(default)]
    pub category: String,
    pub units: Vec<NewItemUnit>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Item {
    pub id: Uuid,
    pub company_id: Uuid,
    pub sku: String,
    pub name: String,
    pub base_unit_name: String,
    pub tax_rate_percent: Decimal,
    pub price_includes_tax: bool,
    pub track_stock: bool,
    pub is_active: bool,
    pub min_stock: Decimal,
    pub category: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ItemPrice {
    pub list_type: String,
    pub price: Decimal,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ItemUnit {
    pub id: Uuid,
    pub company_id: Uuid,
    pub item_id: Uuid,
    pub name: String,
    pub factor_to_base: Decimal,
    pub barcode: Option<String>,
    pub selling_price: Option<Decimal>,
    pub is_base: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemDetail {
    pub item: Item,
    pub units: Vec<ItemUnit>,
    pub prices: Vec<ItemPrice>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct StockPositionRow {
    pub warehouse_id: Uuid,
    pub item_id: Uuid,
    pub quantity: Decimal,
    pub average_cost: Decimal,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Invoice {
    pub id: Uuid,
    pub company_id: Uuid,
    pub branch_id: Uuid,
    pub warehouse_id: Uuid,
    pub party_id: Option<Uuid>,
    pub invoice_type: String,
    pub device_id: String,
    pub sequence: i64,
    pub document_number: String,
    pub business_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    pub settlement: String,
    pub gross: Decimal,
    pub discount: Decimal,
    pub invoice_discount: Decimal,
    pub net: Decimal,
    pub tax: Decimal,
    pub table_tax: Decimal,
    pub total: Decimal,
    pub cogs_total: Decimal,
    pub remaining_amount: Decimal,
    pub status: String,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub client_uuid: Option<Uuid>,
    pub sales_rep: Option<String>,
    pub note: String,
    pub void_reason: Option<String>,
    pub voided_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct InvoiceLineRow {
    pub id: Uuid,
    pub company_id: Uuid,
    pub invoice_id: Uuid,
    pub line_no: i32,
    pub item_id: Option<Uuid>,
    pub description: String,
    pub unit_name: String,
    pub quantity_in_unit: Decimal,
    pub quantity_base: Decimal,
    pub unit_price: Decimal,
    pub discount_type: String,
    pub discount_value: Decimal,
    pub tax_rate_percent: Decimal,
    pub price_includes_tax: bool,
    pub gross: Decimal,
    pub discount: Decimal,
    pub net: Decimal,
    pub tax: Decimal,
    pub total: Decimal,
    pub unit_cost_applied: Option<Decimal>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InvoiceDetail {
    pub invoice: Invoice,
    pub lines: Vec<InvoiceLineRow>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct User {
    pub id: Uuid,
    pub company_id: Uuid,
    pub email: String,
    pub name: String,
    pub permissions: serde_json::Value,
    #[serde(skip_serializing)]
    pub password_hash: String,
    #[serde(skip_serializing)]
    pub pin_hash: Option<String>,
    #[serde(skip_serializing)]
    pub pin_attempts: i32,
    #[serde(skip_serializing)]
    pub pin_locked_until: Option<DateTime<Utc>>,
    pub role: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Payment {
    pub id: Uuid,
    pub company_id: Uuid,
    pub branch_id: Uuid,
    pub party_id: Uuid,
    pub kind: String,
    pub amount: Decimal,
    pub business_date: NaiveDate,
    pub method: String,
    pub device_id: String,
    pub sequence: i64,
    pub document_number: String,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}
