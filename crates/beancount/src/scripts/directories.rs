//! Port of `beancount/scripts/directories.py`.

use std::collections::HashSet;
use std::path::Path;

use crate::core::account;
use crate::core::data::Directive;
use crate::core::getters;

#[derive(Debug, Clone, PartialEq)]
pub struct ValidateDirectoryError {
    pub message: String,
}

/// Port of `directories.py::validate_directory`.
pub fn validate_directory(
    accounts: &HashSet<String>,
    document_dir: &Path,
) -> Vec<ValidateDirectoryError> {
    // Generate all parent accounts so parent dirs don't warn.
    let mut accounts_with_parents: HashSet<String> = accounts.clone();
    for account_ in accounts {
        let mut cur = account_.clone();
        while let Some(parent) = account::parent(&cur) {
            if accounts_with_parents.contains(&parent) {
                break;
            }
            accounts_with_parents.insert(parent.clone());
            cur = parent;
        }
    }

    let mut errors = Vec::new();
    #[cfg(feature = "walk")]
    for entry in account::walk_support::walk(document_dir) {
        if !accounts_with_parents.contains(&entry.account_name) {
            errors.push(ValidateDirectoryError {
                message: format!(
                    "Invalid directory '{}': no corresponding account '{}'",
                    entry.root.display(),
                    entry.account_name
                ),
            });
        }
    }
    let _ = document_dir;
    errors
}

/// Port of `directories.py::validate_directories`.
pub fn validate_directories<'a, I>(entries: &[Directive], document_dirs: I) -> Vec<ValidateDirectoryError>
where
    I: IntoIterator<Item = &'a Path>,
{
    let accounts: HashSet<String> = getters::get_accounts(entries).into_iter().collect();
    let mut all_errors = Vec::new();
    for d in document_dirs {
        all_errors.extend(validate_directory(&accounts, d));
    }
    all_errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn validate_directory_reports_unknown_account() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("Assets/UnknownAccount")).unwrap();
        let accounts: HashSet<String> = ["Assets:Cash".to_string()].into_iter().collect();
        let errors = validate_directory(&accounts, tmp.path());
        assert!(errors.iter().any(|e| e.message.contains("UnknownAccount")));
    }

    #[test]
    fn validate_directory_accepts_parent_directory_of_known_account() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("Assets/Cash")).unwrap();
        let accounts: HashSet<String> = ["Assets:Cash".to_string()].into_iter().collect();
        let errors = validate_directory(&accounts, tmp.path());
        assert!(errors.is_empty());
    }
}
