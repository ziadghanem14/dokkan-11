//! Owner-controlled permissions: role defaults + per-user overrides.
//! The owner always has everything and cannot be restricted; everyone
//! else's effective set is role defaults with the owner's explicit
//! grants/revokes applied on top.

use serde_json::{Map, Value};
use std::collections::BTreeSet;

pub const ALL_PERMISSIONS: &[&str] = &[
    "sell",
    "purchase",
    "returns",
    "items",
    "parties",
    "payments",
    "expenses",
    "cheques",
    "installments",
    "shift",
    "stock",
    "reports",
    "import",
    "settings",
    "backup",
    "period_lock",
    "sales_history",
    "void_invoice",
    "stock_adjust",
    "drawer",
    "below_cost",
    "price_override",
    "party_credit",
    "users",
];

pub fn role_defaults(role: &str) -> BTreeSet<&'static str> {
    let keys: &[&str] = match role {
        "owner" => ALL_PERMISSIONS,
        // Admin runs the shop day to day but does not manage users.
        "admin" => &[
            "sell",
            "purchase",
            "returns",
            "items",
            "parties",
            "payments",
            "expenses",
            "cheques",
            "installments",
            "shift",
            "stock",
            "reports",
            "import",
            "settings",
            "backup",
            "period_lock",
            "sales_history",
            "void_invoice",
            "stock_adjust",
            "drawer",
            "below_cost",
            "price_override",
            "party_credit",
        ],
        "cashier" => &[
            "sell",
            "returns",
            "parties",
            "payments",
            "expenses",
            "installments",
            "shift",
            "stock",
            "sales_history",
        ],
        "accountant" => &[
            "parties",
            "payments",
            "expenses",
            "cheques",
            "installments",
            "stock",
            "reports",
            "period_lock",
            "sales_history",
            // No stock_adjust: a count surplus books a cash refund, so
            // counting stays with owner/admin unless granted explicitly.
        ],
        _ => &[],
    };
    keys.iter().copied().collect()
}

/// Effective permission keys for a user. `overrides` is the stored JSON
/// object of key -> bool the owner set explicitly.
pub fn effective_permissions(role: &str, overrides: &Value) -> BTreeSet<String> {
    if role == "owner" {
        return ALL_PERMISSIONS.iter().map(|k| k.to_string()).collect();
    }
    let mut set: BTreeSet<String> = role_defaults(role)
        .into_iter()
        .map(|k| k.to_string())
        .collect();
    if let Value::Object(map) = overrides {
        for (key, value) in map {
            // Cashiers never override prices or sell below cost,
            // even if an override was saved by mistake.
            if !ALL_PERMISSIONS.contains(&key.as_str())
                || key == "users"
                || (role == "cashier" && (key == "price_override" || key == "below_cost"))
            {
                continue;
            }
            match value.as_bool() {
                Some(true) => {
                    set.insert(key.clone());
                }
                Some(false) => {
                    set.remove(key);
                }
                None => {}
            }
        }
    }
    set
}

/// Validate + normalize an overrides object coming from the owner:
/// known keys only, boolean values only, "users" never grantable.
pub fn sanitize_overrides(input: &Value) -> Result<Value, String> {
    if input.is_null() {
        return Ok(Value::Object(Map::new()));
    }
    let Value::Object(map) = input else {
        return Err("permissions must be an object".into());
    };
    let mut clean = Map::new();
    for (key, value) in map {
        if !ALL_PERMISSIONS.contains(&key.as_str()) {
            return Err(format!("unknown permission {key}"));
        }
        if key == "users" {
            return Err("users permission belongs to the owner only".into());
        }
        let Some(flag) = value.as_bool() else {
            return Err(format!("permission {key} must be true or false"));
        };
        clean.insert(key.clone(), Value::Bool(flag));
    }
    Ok(Value::Object(clean))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn role_defaults_cover_new_permissions() {
        // Frontend ROLE_DEFAULTS mirrors these; drift here makes the
        // owner's checkbox save silently not take effect for new keys.
        let admin = role_defaults("admin");
        for key in ALL_PERMISSIONS {
            if *key != "users" {
                assert!(admin.contains(key), "admin missing {key}");
            }
        }
        assert!(role_defaults("cashier").contains("sales_history"));
        assert!(role_defaults("accountant").contains("sales_history"));
        assert!(!role_defaults("accountant").contains("stock_adjust"));
        assert!(!role_defaults("cashier").contains("party_credit"));
    }

    #[test]
    fn owner_always_has_everything() {
        let set = effective_permissions("owner", &json!({"sell": false, "users": false}));
        assert_eq!(set.len(), ALL_PERMISSIONS.len());
    }

    #[test]
    fn overrides_grant_and_revoke() {
        let set = effective_permissions("cashier", &json!({"reports": true, "expenses": false}));
        assert!(set.contains("sell"));
        assert!(set.contains("reports"));
        assert!(!set.contains("expenses"));
        assert!(!set.contains("users"));
    }

    #[test]
    fn users_permission_never_grantable() {
        assert!(sanitize_overrides(&json!({"users": true})).is_err());
        assert!(sanitize_overrides(&json!({"nope": true})).is_err());
        assert!(sanitize_overrides(&json!({"sell": true})).is_ok());
    }
}
