//! Port of `beancount/ops/documents.py` — document auto-discovery.

use std::collections::BTreeSet;
use std::path::Path;

use chrono::NaiveDate;
use once_cell::sync::Lazy;
use regex::Regex;

use crate::core::account::walk_support::walk;
use crate::core::data::{new_metadata, Directive, Document, Meta};
use crate::core::getters::get_accounts;
use crate::parser::options::OptionsMap;

/// An error from trying to find the documents.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentError {
    pub source: Meta,
    pub message: String,
    pub entry: Option<Document>,
}

static DATED_FILENAME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(\d\d\d\d)-(\d\d)-(\d\d).(.*)").unwrap());

/// Check files for document directives and create documents directives
/// automatically. Port of `documents.process_documents`.
pub fn process_documents(
    mut entries: Vec<Directive>,
    options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<DocumentError>) {
    let filename = options_map.filename.clone().unwrap_or_default();

    let mut autodoc_entries: Vec<Directive> = Vec::new();
    let mut autodoc_errors: Vec<DocumentError> = Vec::new();

    if !options_map.documents.is_empty() {
        let accounts = get_accounts(&entries);
        for directory in &options_map.documents {
            let normed = normpath(directory);
            let (new_entries, new_errors) =
                find_documents(&normed, &filename, Some(&accounts), false);
            autodoc_entries.extend(new_entries.into_iter().map(Directive::Document));
            autodoc_errors.extend(new_errors);
        }
    }

    entries.extend(autodoc_entries);
    entries.sort_by_key(crate::core::data::entry_sortkey);

    (entries, autodoc_errors)
}

/// Verify that the document entries point to existing files. Port of
/// `documents.verify_document_files_exist`.
pub fn verify_document_files_exist(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<DocumentError>) {
    let mut errors = Vec::new();
    for entry in &entries {
        if let Directive::Document(doc) = entry {
            if !Path::new(&doc.filename).exists() {
                errors.push(DocumentError {
                    source: doc.meta.clone(),
                    message: format!("File does not exist: \"{}\"", doc.filename),
                    entry: Some(doc.clone()),
                });
            }
        }
    }
    (entries, errors)
}

/// Find dated document files under the given directory. Port of
/// `documents.find_documents`.
pub fn find_documents(
    directory: &str,
    input_filename: &str,
    accounts_only: Option<&BTreeSet<String>>,
    strict: bool,
) -> (Vec<Document>, Vec<DocumentError>) {
    let mut errors = Vec::new();

    // Compute the documents directory name relative to the beancount input
    // file itself.
    let resolved: std::path::PathBuf = if Path::new(directory).is_absolute() {
        std::path::PathBuf::from(directory)
    } else {
        let input_directory = Path::new(input_filename)
            .parent()
            .unwrap_or_else(|| Path::new(""));
        let joined = input_directory.join(directory);
        let normed = normpath(&joined.to_string_lossy());
        match std::fs::canonicalize(&normed) {
            Ok(p) => p,
            Err(_) => std::path::PathBuf::from(normed),
        }
    };

    if !resolved.exists() {
        let meta = new_metadata(input_filename, 0, None);
        let error = DocumentError {
            source: meta,
            message: format!("Document root '{}' does not exist", resolved.display()),
            entry: None,
        };
        return (Vec::new(), vec![error]);
    }

    let mut entries = Vec::new();
    for walk_entry in walk(&resolved) {
        let account_name = &walk_entry.account_name;
        for filename in &walk_entry.files {
            let caps = match DATED_FILENAME_RE.captures(filename) {
                Some(c) => c,
                None => continue,
            };

            // If a restricting set of accounts was specified, skip document
            // directives found in accounts with no corresponding account name.
            if let Some(accounts) = accounts_only {
                if !accounts.contains(account_name) {
                    if strict {
                        if accounts.iter().any(|a| account_name.starts_with(a)) {
                            errors.push(DocumentError {
                                source: new_metadata(input_filename, 0, None),
                                message: format!(
                                    "Document '{}' found in child account {}",
                                    filename, account_name
                                ),
                                entry: None,
                            });
                        } else if accounts.iter().any(|a| a.starts_with(account_name.as_str())) {
                            errors.push(DocumentError {
                                source: new_metadata(input_filename, 0, None),
                                message: format!(
                                    "Document '{}' found in parent account {}",
                                    filename, account_name
                                ),
                                entry: None,
                            });
                        }
                    }
                    continue;
                }
            }

            let meta = new_metadata(input_filename, 0, None);
            let (y, m, d) = (
                caps[1].parse::<i32>().unwrap(),
                caps[2].parse::<u32>().unwrap(),
                caps[3].parse::<u32>().unwrap(),
            );
            match NaiveDate::from_ymd_opt(y, m, d) {
                None => {
                    errors.push(DocumentError {
                        source: new_metadata(input_filename, 0, None),
                        message: format!(
                            "Invalid date on document file '{}': day is out of range for month",
                            filename
                        ),
                        entry: None,
                    });
                }
                Some(date) => {
                    let full_path = walk_entry.root.join(filename);
                    entries.push(Document {
                        meta,
                        date,
                        account: account_name.clone(),
                        filename: full_path.to_string_lossy().into_owned(),
                        tags: Some(BTreeSet::new()),
                        links: Some(BTreeSet::new()),
                    });
                }
            }
        }
    }

    (entries, errors)
}

/// Minimal port of `os.path.normpath` for the cases the documents pass hits:
/// collapse `.` / `..` / duplicate separators while preserving a leading `/`.
fn normpath(p: &str) -> String {
    let is_abs = p.starts_with('/');
    let mut comps: Vec<&str> = Vec::new();
    for part in p.split('/') {
        match part {
            "" | "." => continue,
            ".." => {
                if matches!(comps.last(), Some(&"..")) || (comps.is_empty() && !is_abs) {
                    comps.push("..");
                } else if !comps.is_empty() {
                    comps.pop();
                } else if !is_abs {
                    comps.push("..");
                }
            }
            other => comps.push(other),
        }
    }
    let body = comps.join("/");
    if is_abs {
        format!("/{}", body)
    } else if body.is_empty() {
        ".".to_string()
    } else {
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, b"").unwrap();
    }

    #[test]
    fn test_find_documents_discovers_dated_files() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        touch(&root.join("Assets/Bank/2020-01-15.statement.pdf"));
        let input = root.join("ledger.beancount");

        let (entries, errors) = find_documents(
            root.to_str().unwrap(),
            input.to_str().unwrap(),
            None,
            false,
        );
        assert!(errors.is_empty());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].date, NaiveDate::from_ymd_opt(2020, 1, 15).unwrap());
        assert_eq!(entries[0].account, "Assets:Bank");
    }

    #[test]
    fn test_find_documents_ignores_undated_files() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        touch(&root.join("Assets/Bank/notes.txt"));
        let input = root.join("ledger.beancount");
        let (entries, errors) = find_documents(
            root.to_str().unwrap(),
            input.to_str().unwrap(),
            None,
            false,
        );
        assert!(errors.is_empty());
        assert!(entries.is_empty());
    }

    #[test]
    fn test_find_documents_missing_root_errors() {
        let tmp = TempDir::new().unwrap();
        let input = tmp.path().join("ledger.beancount");
        let missing = tmp.path().join("nonexistent");
        let (entries, errors) = find_documents(
            missing.to_str().unwrap(),
            input.to_str().unwrap(),
            None,
            false,
        );
        assert!(entries.is_empty());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("does not exist"));
    }

    #[test]
    fn test_find_documents_invalid_date() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        touch(&root.join("Assets/Bank/2020-13-32.statement.pdf"));
        let input = root.join("ledger.beancount");
        let (entries, errors) = find_documents(
            root.to_str().unwrap(),
            input.to_str().unwrap(),
            None,
            false,
        );
        assert!(entries.is_empty());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Invalid date"));
    }

    #[test]
    fn test_find_documents_no_constraint() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        touch(&root.join("Assets/Bank/2020-01-15.a.pdf"));
        touch(&root.join("Expenses/Food/2020-02-20.b.pdf"));
        let input = root.join("ledger.beancount");
        let (entries, errors) = find_documents(
            root.to_str().unwrap(),
            input.to_str().unwrap(),
            None,
            false,
        );
        assert!(errors.is_empty());
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn test_find_documents_with_account_constraint() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        touch(&root.join("Assets/Bank/2020-01-15.a.pdf"));
        touch(&root.join("Expenses/Food/2020-02-20.b.pdf"));
        let input = root.join("ledger.beancount");
        let mut accounts = BTreeSet::new();
        accounts.insert("Assets:Bank".to_string());
        let (entries, errors) = find_documents(
            root.to_str().unwrap(),
            input.to_str().unwrap(),
            Some(&accounts),
            false,
        );
        assert!(errors.is_empty());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].account, "Assets:Bank");
    }

    #[test]
    fn test_verify_document_files_exist() {
        let tmp = TempDir::new().unwrap();
        let existing = tmp.path().join("real.pdf");
        fs::write(&existing, b"").unwrap();
        let entries = vec![
            Directive::Document(Document {
                meta: new_metadata("ledger.beancount", 1, None),
                date: NaiveDate::from_ymd_opt(2020, 1, 1).unwrap(),
                account: "Assets:Bank".into(),
                filename: existing.to_string_lossy().into_owned(),
                tags: None,
                links: None,
            }),
            Directive::Document(Document {
                meta: new_metadata("ledger.beancount", 2, None),
                date: NaiveDate::from_ymd_opt(2020, 1, 2).unwrap(),
                account: "Assets:Bank".into(),
                filename: tmp.path().join("ghost.pdf").to_string_lossy().into_owned(),
                tags: None,
                links: None,
            }),
        ];
        let (out, errors) = verify_document_files_exist(entries, &OptionsMap::default());
        assert_eq!(out.len(), 2);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("File does not exist"));
    }

    #[test]
    fn test_process_documents_restricts_to_known_accounts() {
        use crate::core::data::Open;
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        touch(&root.join("docs/Assets/Bank/2020-01-15.a.pdf"));
        touch(&root.join("docs/Expenses/Food/2020-02-20.b.pdf"));
        let input = root.join("ledger.beancount");

        let entries = vec![Directive::Open(Open {
            meta: new_metadata(input.to_str().unwrap(), 1, None),
            date: NaiveDate::from_ymd_opt(2019, 1, 1).unwrap(),
            account: "Assets:Bank".into(),
            currencies: None,
            booking: None,
        })];

        let options = OptionsMap {
            filename: Some(input.to_string_lossy().into_owned()),
            documents: vec![root.join("docs").to_string_lossy().into_owned()],
            ..OptionsMap::default()
        };

        let (out, errors) = process_documents(entries, &options);
        assert!(errors.is_empty());
        // Only the Assets:Bank document is kept (Expenses:Food has no account).
        let docs: Vec<_> = out
            .iter()
            .filter(|e| matches!(e, Directive::Document(_)))
            .collect();
        assert_eq!(docs.len(), 1);
    }

    #[test]
    fn test_process_documents_no_dirs_is_noop() {
        let entries: Vec<Directive> = vec![];
        let (out, errors) = process_documents(entries, &OptionsMap::default());
        assert!(out.is_empty());
        assert!(errors.is_empty());
    }
}
