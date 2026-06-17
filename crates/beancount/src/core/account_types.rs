//! Port of `beancount/core/account_types.py`.

use crate::core::account;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AccountTypes {
    pub assets: String,
    pub liabilities: String,
    pub equity: String,
    pub income: String,
    pub expenses: String,
}

impl AccountTypes {
    pub fn new(
        assets: &str,
        liabilities: &str,
        equity: &str,
        income: &str,
        expenses: &str,
    ) -> Self {
        Self {
            assets: assets.into(),
            liabilities: liabilities.into(),
            equity: equity.into(),
            income: income.into(),
            expenses: expenses.into(),
        }
    }

    /// Index of an account type in upstream's tuple order (assets=0,
    /// liabilities=1, equity=2, income=3, expenses=4). Returns 5 if no match.
    pub fn index(&self, type_name: &str) -> usize {
        if type_name == self.assets {
            0
        } else if type_name == self.liabilities {
            1
        } else if type_name == self.equity {
            2
        } else if type_name == self.income {
            3
        } else if type_name == self.expenses {
            4
        } else {
            5
        }
    }
}

impl Default for AccountTypes {
    fn default() -> Self {
        AccountTypes::new("Assets", "Liabilities", "Equity", "Income", "Expenses")
    }
}

pub fn default_account_types() -> AccountTypes {
    AccountTypes::default()
}

pub fn get_account_type(account_name: &str) -> &str {
    account_name.split(account::SEP).next().unwrap_or("")
}

pub fn get_account_sort_key(types: &AccountTypes, account_name: &str) -> (usize, String) {
    let ty = get_account_type(account_name);
    (types.index(ty), account_name.to_string())
}

pub fn is_account_type(account_type: &str, account_name: &str) -> bool {
    let prefix = format!("{}{}", account_type, account::SEP);
    account_name.starts_with(&prefix)
}

pub fn is_root_account(account_name: &str) -> bool {
    static RE: once_cell::sync::Lazy<regex::Regex> =
        once_cell::sync::Lazy::new(|| regex::Regex::new(r"^[A-Z][A-Za-z0-9\-]+$").unwrap());
    !account_name.is_empty() && RE.is_match(account_name)
}

pub fn is_balance_sheet_account(account_name: &str, types: &AccountTypes) -> bool {
    let ty = get_account_type(account_name);
    ty == types.assets || ty == types.liabilities || ty == types.equity
}

pub fn is_income_statement_account(account_name: &str, types: &AccountTypes) -> bool {
    let ty = get_account_type(account_name);
    ty == types.income || ty == types.expenses
}

pub fn is_equity_account(account_name: &str, types: &AccountTypes) -> bool {
    get_account_type(account_name) == types.equity
}

pub fn is_inverted_account(account_name: &str, types: &AccountTypes) -> bool {
    let ty = get_account_type(account_name);
    ty == types.liabilities || ty == types.income || ty == types.equity
}

pub fn get_account_sign(account_name: &str, types: Option<&AccountTypes>) -> i32 {
    let default;
    let types = match types {
        Some(t) => t,
        None => {
            default = AccountTypes::default();
            &default
        }
    };
    let ty = get_account_type(account_name);
    if ty == types.assets || ty == types.expenses {
        1
    } else {
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_types() {
        let t = AccountTypes::default();
        assert_eq!(t.assets, "Assets");
        assert_eq!(t.expenses, "Expenses");
    }

    #[test]
    fn account_type_lookup() {
        assert_eq!(get_account_type("Assets:Cash"), "Assets");
        assert_eq!(get_account_type("Income:Salary"), "Income");
    }

    #[test]
    fn balance_vs_income_sheet() {
        let t = AccountTypes::default();
        assert!(is_balance_sheet_account("Assets:Cash", &t));
        assert!(!is_balance_sheet_account("Income:Salary", &t));
        assert!(is_income_statement_account("Expenses:Food", &t));
    }

    #[test]
    fn sign_of_account() {
        assert_eq!(get_account_sign("Assets:Cash", None), 1);
        assert_eq!(get_account_sign("Liabilities:Loan", None), -1);
        assert_eq!(get_account_sign("Expenses:Food", None), 1);
        assert_eq!(get_account_sign("Income:Salary", None), -1);
    }

    #[test]
    fn root_account_predicate() {
        assert!(is_root_account("Assets"));
        assert!(!is_root_account("Assets:Cash"));
        assert!(!is_root_account(""));
    }

    #[test]
    fn sort_key_uses_index() {
        let t = AccountTypes::default();
        let k1 = get_account_sort_key(&t, "Assets:Cash");
        let k2 = get_account_sort_key(&t, "Expenses:Food");
        assert!(k1 < k2);
    }
}
