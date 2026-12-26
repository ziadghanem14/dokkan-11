use crate::models::*;
use crate::{Db, DbError, DbResult};
use dokkan_core::units::{ItemUnits, Unit};
use rust_decimal::Decimal;
use uuid::Uuid;

impl Db {
    pub async fn create_company(&self, name: &str) -> DbResult<Company> {
        let company = sqlx::query_as::<_, Company>(
            "INSERT INTO companies (id, name) VALUES ($1, $2) RETURNING *",
        )
        .bind(Uuid::now_v7())
        .bind(name)
        .fetch_one(&self.pool)
        .await
        .map_err(DbError::map_conflict)?;
        Ok(company)
    }

    pub async fn create_branch(&self, company_id: Uuid, name: &str) -> DbResult<Branch> {
        let branch = sqlx::query_as::<_, Branch>(
            "INSERT INTO branches (id, company_id, name) VALUES ($1, $2, $3) RETURNING *",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(name)
        .fetch_one(&self.pool)
        .await
        .map_err(DbError::map_conflict)?;
        Ok(branch)
    }

    pub async fn list_branches(&self, company_id: Uuid) -> DbResult<Vec<Branch>> {
        Ok(sqlx::query_as::<_, Branch>(
            "SELECT * FROM branches WHERE company_id = $1 ORDER BY created_at",
        )
        .bind(company_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn create_warehouse(
        &self,
        company_id: Uuid,
        branch_id: Uuid,
        name: &str,
    ) -> DbResult<Warehouse> {
        let warehouse = sqlx::query_as::<_, Warehouse>(
            "INSERT INTO warehouses (id, company_id, branch_id, name)
             VALUES ($1, $2, $3, $4) RETURNING *",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(branch_id)
        .bind(name)
        .fetch_one(&self.pool)
        .await
        .map_err(DbError::map_conflict)?;
        Ok(warehouse)
    }

    pub async fn list_warehouses(&self, company_id: Uuid) -> DbResult<Vec<Warehouse>> {
        Ok(sqlx::query_as::<_, Warehouse>(
            "SELECT * FROM warehouses WHERE company_id = $1 ORDER BY created_at",
        )
        .bind(company_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn create_party(&self, company_id: Uuid, new: &NewParty) -> DbResult<Party> {
        if new.kind != "customer" && new.kind != "supplier" {
            return Err(DbError::Validation(format!(
                "يجب أن يكون نوع الطرف customer أو supplier، والقيمة {}",
                new.kind
            )));
        }
        let credit_policy = new.credit_policy.as_deref().unwrap_or("warn");
        if credit_policy != "warn" && credit_policy != "block" {
            return Err(DbError::Validation(format!(
                "يجب أن تكون سياسة الائتمان warn أو block، والقيمة {credit_policy}"
            )));
        }
        dokkan_core::parties::validate_credit_limit(new.credit_limit)
            .map_err(|e| DbError::Validation(e.to_string()))?;
        let party = sqlx::query_as::<_, Party>(
            "INSERT INTO parties (id, company_id, kind, name, phone, tax_id, credit_limit, credit_policy)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING *",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(&new.kind)
        .bind(&new.name)
        .bind(&new.phone)
        .bind(&new.tax_id)
        .bind(new.credit_limit)
        .bind(credit_policy)
        .fetch_one(&self.pool)
        .await
        .map_err(DbError::map_conflict)?;
        Ok(party)
    }

    pub async fn get_party(&self, company_id: Uuid, party_id: Uuid) -> DbResult<Party> {
        sqlx::query_as::<_, Party>("SELECT * FROM parties WHERE company_id = $1 AND id = $2")
            .bind(company_id)
            .bind(party_id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(DbError::NotFound("الطرف"))
    }

    pub async fn list_parties(&self, company_id: Uuid, kind: Option<&str>) -> DbResult<Vec<Party>> {
        Ok(sqlx::query_as::<_, Party>(
            "SELECT * FROM parties
              WHERE company_id = $1 AND ($2::text IS NULL OR kind = $2)
              ORDER BY name",
        )
        .bind(company_id)
        .bind(kind)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Create an item with its units in one transaction. Unit rules
    /// (exactly one base, unique barcodes, positive factors) are validated
    /// by dokkan-core before anything is written.
    pub async fn create_item(&self, company_id: Uuid, new: &NewItem) -> DbResult<ItemDetail> {
        let base_unit_name = new
            .base_unit_name
            .clone()
            .unwrap_or_else(|| "قطعة".to_string());
        let units_input: Vec<NewItemUnit> = if new.units.is_empty() {
            vec![NewItemUnit {
                name: base_unit_name.clone(),
                factor_to_base: Decimal::ONE,
                barcode: None,
                selling_price: None,
                is_base: true,
            }]
        } else {
            new.units.clone()
        };
        // Core validation: base unit must be the factor-1 unit named as base.
        let core_units: Vec<Unit> = units_input
            .iter()
            .map(|u| {
                let mut unit = Unit::new(u.name.clone(), u.factor_to_base);
                if let Some(barcode) = &u.barcode {
                    unit = unit.with_barcode(barcode.clone());
                }
                if let Some(price) = u.selling_price {
                    unit = unit.with_price(price);
                }
                unit
            })
            .collect();
        let validated = ItemUnits::new(core_units)?;
        if validated.base_unit().name != base_unit_name {
            return Err(DbError::Validation(format!(
                "الوحدة الأساسية هي {} لكن اسم الوحدة الأساسية {base_unit_name}",
                validated.base_unit().name
            )));
        }
        for unit in &units_input {
            if unit.is_base != (unit.factor_to_base == Decimal::ONE) {
                return Err(DbError::Validation(format!(
                    "علامة الوحدة الأساسية للوحدة {} لا تطابق عاملها",
                    unit.name
                )));
            }
        }

        let mut tx = self.pool.begin().await?;
        let item = sqlx::query_as::<_, Item>(
            "INSERT INTO items (id, company_id, sku, name, base_unit_name, tax_rate_percent, price_includes_tax, track_stock, min_stock, category)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING *",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(&new.sku)
        .bind(&new.name)
        .bind(&base_unit_name)
        .bind(new.tax_rate_percent.unwrap_or(Decimal::ZERO))
        .bind(new.price_includes_tax.unwrap_or(false))
        .bind(new.track_stock.unwrap_or(true))
        .bind(new.min_stock.unwrap_or(Decimal::ZERO).max(Decimal::ZERO))
        .bind(new.category.trim())
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::map_conflict)?;

        let mut units = Vec::new();
        for unit in &units_input {
            let row = sqlx::query_as::<_, ItemUnit>(
                "INSERT INTO item_units (id, company_id, item_id, name, factor_to_base, barcode, selling_price, is_base)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING *",
            )
            .bind(Uuid::now_v7())
            .bind(company_id)
            .bind(item.id)
            .bind(&unit.name)
            .bind(unit.factor_to_base)
            .bind(&unit.barcode)
            .bind(unit.selling_price)
            .bind(unit.is_base)
            .fetch_one(&mut *tx)
            .await
            .map_err(DbError::map_conflict)?;
            units.push(row);
        }
        tx.commit().await?;
        Ok(ItemDetail {
            item,
            units,
            prices: Vec::new(),
        })
    }

    pub async fn update_item(
        &self,
        company_id: Uuid,
        item_id: Uuid,
        update: &UpdateItem,
    ) -> DbResult<ItemDetail> {
        if update.name.trim().is_empty() {
            return Err(DbError::Validation("اسم الصنف مطلوب".into()));
        }
        if update.tax_rate_percent < Decimal::ZERO {
            return Err(DbError::Validation("لا يجوز أن تكون نسبة الضريبة سالبة".into()));
        }
        let existing = self.get_item(company_id, item_id).await?;
        // Existing units keep name+factor (invoice lines reference them);
        // they may only change barcode/price. New units may be added.
        for old in &existing.units {
            match update.units.iter().find(|u| u.name == old.name) {
                None => {
                    return Err(DbError::Validation(format!(
                        "الوحدة {} موجودة أصلًا ولا يجوز حذفها",
                        old.name
                    )))
                }
                Some(new)
                    if new.factor_to_base != old.factor_to_base || new.is_base != old.is_base =>
                {
                    return Err(DbError::Validation(format!(
                        "لا يجوز تغيير عامل الوحدة {} بعد إنشائها",
                        old.name
                    )))
                }
                _ => {}
            }
        }
        let core_units: Vec<Unit> = update
            .units
            .iter()
            .map(|u| {
                let mut unit = Unit::new(u.name.clone(), u.factor_to_base);
                if let Some(barcode) = &u.barcode {
                    unit = unit.with_barcode(barcode.clone());
                }
                if let Some(price) = u.selling_price {
                    unit = unit.with_price(price);
                }
                unit
            })
            .collect();
        let validated = ItemUnits::new(core_units)?;
        if validated.base_unit().name != existing.item.base_unit_name {
            return Err(DbError::Validation(
                "لا يجوز تغيير الوحدة الأساسية بعد إنشائها".into(),
            ));
        }

        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "UPDATE items SET name = $3, tax_rate_percent = $4, price_includes_tax = $5,
                    track_stock = $6, is_active = $7, min_stock = $8, category = $9
              WHERE company_id = $1 AND id = $2",
        )
        .bind(company_id)
        .bind(item_id)
        .bind(update.name.trim())
        .bind(update.tax_rate_percent)
        .bind(update.price_includes_tax)
        .bind(update.track_stock)
        .bind(update.is_active)
        .bind(update.min_stock.max(Decimal::ZERO))
        .bind(update.category.trim())
        .execute(&mut *tx)
        .await
        .map_err(DbError::map_conflict)?;
        for unit in &update.units {
            if let Some(old) = existing.units.iter().find(|u| u.name == unit.name) {
                sqlx::query(
                    "UPDATE item_units SET barcode = $3, selling_price = $4
                      WHERE company_id = $1 AND id = $2",
                )
                .bind(company_id)
                .bind(old.id)
                .bind(&unit.barcode)
                .bind(unit.selling_price)
                .execute(&mut *tx)
                .await
                .map_err(DbError::map_conflict)?;
            } else {
                sqlx::query(
                    "INSERT INTO item_units (id, company_id, item_id, name, factor_to_base, barcode, selling_price, is_base)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                )
                .bind(Uuid::now_v7())
                .bind(company_id)
                .bind(item_id)
                .bind(&unit.name)
                .bind(unit.factor_to_base)
                .bind(&unit.barcode)
                .bind(unit.selling_price)
                .bind(unit.is_base)
                .execute(&mut *tx)
                .await
                .map_err(DbError::map_conflict)?;
            }
        }
        tx.commit().await?;
        self.get_item(company_id, item_id).await
    }

    pub async fn get_item(&self, company_id: Uuid, item_id: Uuid) -> DbResult<ItemDetail> {
        let item =
            sqlx::query_as::<_, Item>("SELECT * FROM items WHERE company_id = $1 AND id = $2")
                .bind(company_id)
                .bind(item_id)
                .fetch_optional(&self.pool)
                .await?
                .ok_or(DbError::NotFound("الصنف"))?;
        let units = sqlx::query_as::<_, ItemUnit>(
            "SELECT * FROM item_units WHERE company_id = $1 AND item_id = $2 ORDER BY factor_to_base",
        )
        .bind(company_id)
        .bind(item_id)
        .fetch_all(&self.pool)
        .await?;
        let prices = sqlx::query_as::<_, ItemPrice>(
            "SELECT list_type, price FROM item_prices WHERE company_id = $1 AND item_id = $2",
        )
        .bind(company_id)
        .bind(item_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(ItemDetail {
            item,
            units,
            prices,
        })
    }

    /// All item details in 3 queries (POS load used to fetch each
    /// item separately: N+1 requests after every sale).
    pub async fn list_item_details(&self, company_id: Uuid) -> DbResult<Vec<ItemDetail>> {
        let items = self.list_items(company_id).await?;
        let ids: Vec<Uuid> = items.iter().map(|item| item.id).collect();
        let units = sqlx::query_as::<_, ItemUnit>(
            "SELECT * FROM item_units WHERE company_id = $1 AND item_id = ANY($2)
              ORDER BY factor_to_base",
        )
        .bind(company_id)
        .bind(&ids)
        .fetch_all(&self.pool)
        .await?;
        #[derive(sqlx::FromRow)]
        struct PriceRow {
            item_id: Uuid,
            list_type: String,
            price: Decimal,
        }
        let prices = sqlx::query_as::<_, PriceRow>(
            "SELECT item_id, list_type, price FROM item_prices
              WHERE company_id = $1 AND item_id = ANY($2)",
        )
        .bind(company_id)
        .bind(&ids)
        .fetch_all(&self.pool)
        .await?;
        Ok(items
            .into_iter()
            .map(|item| ItemDetail {
                units: units
                    .iter()
                    .filter(|unit| unit.item_id == item.id)
                    .cloned()
                    .collect(),
                prices: prices
                    .iter()
                    .filter(|price| price.item_id == item.id)
                    .map(|price| ItemPrice {
                        list_type: price.list_type.clone(),
                        price: price.price,
                    })
                    .collect(),
                item,
            })
            .collect())
    }

    pub async fn list_items(&self, company_id: Uuid) -> DbResult<Vec<Item>> {
        Ok(
            sqlx::query_as::<_, Item>("SELECT * FROM items WHERE company_id = $1 ORDER BY name")
                .bind(company_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    /// Bulk-adjust base-unit selling prices by percent (e.g. +10 or
    /// -5), optionally one category. Returns rows changed.
    pub async fn bulk_adjust_prices(
        &self,
        company_id: Uuid,
        percent: Decimal,
        category: Option<&str>,
    ) -> DbResult<u64> {
        if percent <= Decimal::from(-100) {
            return Err(crate::DbError::Validation(
                "يجب أن تكون نسبة التعديل أكبر من ‎-100%‎ حتى لا يصبح السعر صفرًا أو سالبًا".into(),
            ));
        }
        let factor = Decimal::ONE + percent / Decimal::from(100);
        let result = sqlx::query(
            "UPDATE item_units u
                SET selling_price = ROUND(u.selling_price * $2, 2)
               FROM items it
              WHERE it.company_id = u.company_id AND it.id = u.item_id
                AND u.company_id = $1 AND u.is_base
                AND u.selling_price IS NOT NULL AND u.selling_price > 0
                AND ($3::text IS NULL OR it.category = $3)",
        )
        .bind(company_id)
        .bind(factor)
        .bind(category)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }

    pub async fn set_item_price(
        &self,
        company_id: Uuid,
        item_id: Uuid,
        list_type: &str,
        price: Decimal,
    ) -> DbResult<()> {
        if price < Decimal::ZERO {
            return Err(DbError::Validation("لا يجوز أن يكون السعر سالبًا".into()));
        }
        sqlx::query(
            "INSERT INTO item_prices (company_id, item_id, list_type, price)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (company_id, item_id, list_type) DO UPDATE SET price = EXCLUDED.price",
        )
        .bind(company_id)
        .bind(item_id)
        .bind(list_type)
        .bind(price)
        .execute(&self.pool)
        .await
        .map_err(DbError::map_conflict)?;
        Ok(())
    }

    pub async fn set_customer_price(
        &self,
        company_id: Uuid,
        item_id: Uuid,
        party_id: Uuid,
        price: Decimal,
    ) -> DbResult<()> {
        if price < Decimal::ZERO {
            return Err(DbError::Validation("لا يجوز أن يكون السعر سالبًا".into()));
        }
        sqlx::query(
            "INSERT INTO customer_prices (company_id, item_id, party_id, price)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (company_id, item_id, party_id) DO UPDATE SET price = EXCLUDED.price",
        )
        .bind(company_id)
        .bind(item_id)
        .bind(party_id)
        .bind(price)
        .execute(&self.pool)
        .await
        .map_err(DbError::map_conflict)?;
        Ok(())
    }

    pub async fn stock_positions(
        &self,
        company_id: Uuid,
        warehouse_id: Option<Uuid>,
    ) -> DbResult<Vec<StockPositionRow>> {
        Ok(sqlx::query_as::<_, StockPositionRow>(
            "SELECT warehouse_id, item_id, quantity, average_cost, updated_at
               FROM stock_positions
              WHERE company_id = $1 AND ($2::uuid IS NULL OR warehouse_id = $2)
              ORDER BY warehouse_id, item_id",
        )
        .bind(company_id)
        .bind(warehouse_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn update_party(
        &self,
        company_id: Uuid,
        party_id: Uuid,
        update: &UpdateParty,
    ) -> DbResult<Party> {
        if update.name.trim().is_empty() {
            return Err(DbError::Validation("اسم الطرف مطلوب".into()));
        }
        let credit_policy = update.credit_policy.as_deref().unwrap_or("warn");
        if credit_policy != "warn" && credit_policy != "block" {
            return Err(DbError::Validation(format!(
                "يجب أن تكون سياسة الائتمان warn أو block، والقيمة {credit_policy}"
            )));
        }
        dokkan_core::parties::validate_credit_limit(update.credit_limit)
            .map_err(|e| DbError::Validation(e.to_string()))?;
        sqlx::query_as::<_, Party>(
            "UPDATE parties SET name = $3, phone = $4, tax_id = $5, credit_limit = $6,
                    credit_policy = $7, is_active = $8
              WHERE company_id = $1 AND id = $2 RETURNING *",
        )
        .bind(company_id)
        .bind(party_id)
        .bind(update.name.trim())
        .bind(&update.phone)
        .bind(&update.tax_id)
        .bind(update.credit_limit)
        .bind(credit_policy)
        .bind(update.is_active)
        .fetch_optional(&self.pool)
        .await
        .map_err(DbError::map_conflict)?
        .ok_or(DbError::NotFound("الطرف"))
    }

    /// Active tracked items at or below their minimum stock level.
    pub async fn shortages(&self, company_id: Uuid, warehouse_id: Uuid) -> DbResult<Vec<Shortage>> {
        Ok(sqlx::query_as::<_, Shortage>(
            "SELECT i.id AS item_id, i.sku, i.name, i.base_unit_name,
                    COALESCE(sp.quantity, 0) AS quantity, i.min_stock
               FROM items i
               LEFT JOIN stock_positions sp
                 ON sp.company_id = i.company_id AND sp.item_id = i.id
                AND sp.warehouse_id = $2
              WHERE i.company_id = $1 AND i.is_active AND i.track_stock
                AND i.min_stock > 0
                AND COALESCE(sp.quantity, 0) <= i.min_stock
              ORDER BY (COALESCE(sp.quantity, 0) - i.min_stock), i.name",
        )
        .bind(company_id)
        .bind(warehouse_id)
        .fetch_all(&self.pool)
        .await?)
    }
}
