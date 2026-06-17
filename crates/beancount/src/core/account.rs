//! Port of `beancount/core/account.py`.

use once_cell::sync::Lazy;
use regex::Regex;

pub type Account = String;

pub const SEP: char = ':';
pub const SEP_STR: &str = ":";

// Component-type regex (must start uppercase): \p{Lu}[\p{L}\p{Nd}\-]*
static ACC_COMP_TYPE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\p{Lu}[\p{L}\p{Nd}\-]*$").unwrap());

// Component-name regex (uppercase or digit): [\p{Lu}\p{Nd}][\p{L}\p{Nd}\-]*
static ACC_COMP_NAME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[\p{Lu}\p{Nd}][\p{L}\p{Nd}\-]*$").unwrap());

// Full account regex: TYPE_RE (SEP NAME_RE)+
static ACCOUNT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\p{Lu}[\p{L}\p{Nd}\-]*(?::[\p{Lu}\p{Nd}][\p{L}\p{Nd}\-]*)+$").unwrap()
});

pub fn is_valid_root(s: &str) -> bool {
    ACC_COMP_TYPE_RE.is_match(s)
}

pub fn is_valid_leaf(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    s.split(SEP).all(|comp| ACC_COMP_NAME_RE.is_match(comp))
}

pub fn is_valid(s: &str) -> bool {
    ACCOUNT_RE.is_match(s)
}

pub fn join<'a, I: IntoIterator<Item = &'a str>>(components: I) -> Account {
    let parts: Vec<&str> = components.into_iter().collect();
    parts.join(SEP_STR)
}

pub fn split(account_name: &str) -> Vec<&str> {
    account_name.split(SEP).collect()
}

pub fn parent(account_name: &str) -> Option<Account> {
    if account_name.is_empty() {
        return None;
    }
    let mut parts: Vec<&str> = account_name.split(SEP).collect();
    parts.pop()?;
    Some(parts.join(SEP_STR))
}

pub fn leaf(account_name: &str) -> Option<String> {
    if account_name.is_empty() {
        return None;
    }
    account_name.rsplit(SEP).next().map(String::from)
}

pub fn sans_root(account_name: &str) -> Option<Account> {
    if account_name.is_empty() {
        return None;
    }
    let parts: Vec<&str> = account_name.split(SEP).collect();
    if parts.len() <= 1 {
        return Some(String::new());
    }
    Some(parts[1..].join(SEP_STR))
}

pub fn root(num_components: usize, account_name: &str) -> Account {
    let parts: Vec<&str> = account_name.split(SEP).collect();
    let take = parts.len().min(num_components);
    parts[..take].join(SEP_STR)
}

pub fn has_component(account_name: &str, component: &str) -> bool {
    static CACHE: Lazy<std::sync::Mutex<std::collections::HashMap<String, Regex>>> =
        Lazy::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let pat = format!(r"(^|:){}(:|$)", regex::escape(component));
    let mut cache = CACHE.lock().unwrap();
    let re = cache
        .entry(pat.clone())
        .or_insert_with(|| Regex::new(&pat).unwrap());
    re.is_match(account_name)
}

pub fn commonprefix<'a, I: IntoIterator<Item = &'a str>>(accounts: I) -> Account {
    let lists: Vec<Vec<&str>> = accounts
        .into_iter()
        .map(|a| a.split(SEP).collect())
        .collect();
    if lists.is_empty() {
        return String::new();
    }
    let mut common: Vec<&str> = lists[0].clone();
    for other in &lists[1..] {
        let stop = common.len().min(other.len());
        let mut take = 0;
        while take < stop && common[take] == other[take] {
            take += 1;
        }
        common.truncate(take);
        if common.is_empty() {
            break;
        }
    }
    common.join(SEP_STR)
}

pub fn parents(account_name: &str) -> impl Iterator<Item = Account> + '_ {
    let mut current: Option<Account> = if account_name.is_empty() {
        None
    } else {
        Some(account_name.to_string())
    };
    std::iter::from_fn(move || {
        let next = current.clone()?;
        current = parent(&next);
        if current.as_deref() == Some("") {
            current = None;
        }
        Some(next)
    })
}

pub fn parent_matcher(account_name: &str) -> impl Fn(&str) -> bool {
    let pat = format!(r"^{}($|{})", regex::escape(account_name), SEP);
    let re = Regex::new(&pat).unwrap();
    move |s| re.is_match(s)
}

#[derive(Debug, Clone, Default)]
pub struct AccountTransformer {
    pub rsep: Option<String>,
}

impl AccountTransformer {
    pub fn new(rsep: Option<String>) -> Self {
        Self { rsep }
    }
    pub fn render(&self, account_name: &str) -> String {
        match &self.rsep {
            None => account_name.to_string(),
            Some(rsep) => account_name.replace(SEP, rsep),
        }
    }
    pub fn parse(&self, transformed: &str) -> Account {
        match &self.rsep {
            None => transformed.to_string(),
            Some(rsep) => transformed.replace(rsep, SEP_STR),
        }
    }
}

// `walk()` is gated to keep the default build off of `unicode_normalization` and `std::fs`.
#[cfg(feature = "walk")]
pub mod walk_support {
    use super::*;
    use std::path::PathBuf;
    use unicode_normalization::UnicodeNormalization;

    pub struct WalkEntry {
        pub root: PathBuf,
        pub account_name: Account,
        pub dirs: Vec<String>,
        pub files: Vec<String>,
    }

    pub fn walk(root_directory: impl AsRef<std::path::Path>) -> Vec<WalkEntry> {
        // Mirrors os.walk + NFKC normalize + is_valid filter.
        let mut out = Vec::new();
        let root_dir = root_directory.as_ref();
        for entry in walkdir::WalkDir::new(root_dir).follow_links(true) {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            if !entry.file_type().is_dir() {
                continue;
            }
            let rel = entry.path().strip_prefix(root_dir).unwrap_or(entry.path());
            let acct = rel
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, SEP_STR);
            let acct: String = acct.nfkc().collect();
            if is_valid(&acct) {
                let mut dirs = Vec::new();
                let mut files = Vec::new();
                for child in std::fs::read_dir(entry.path()).into_iter().flatten().flatten() {
                    let name = child.file_name().to_string_lossy().into_owned();
                    if child.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                        dirs.push(name);
                    } else {
                        files.push(name);
                    }
                }
                dirs.sort();
                files.sort();
                out.push(WalkEntry {
                    root: entry.path().to_path_buf(),
                    account_name: acct,
                    dirs,
                    files,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_simple() {
        assert!(is_valid("Assets:Cash"));
        assert!(is_valid("Assets:US:Cash"));
        assert!(!is_valid("Assets")); // root only is not valid
        assert!(!is_valid("assets:cash")); // type must start with uppercase
        assert!(!is_valid("Assets:cash")); // name must start uppercase or digit
        assert!(is_valid("Assets:1Cash")); // digit start allowed
    }

    #[test]
    fn valid_root_leaf() {
        assert!(is_valid_root("Assets"));
        assert!(is_valid_root("Income"));
        assert!(!is_valid_root("Assets:Cash"));
        assert!(is_valid_leaf("Cash"));
        assert!(is_valid_leaf("Cash:Sub"));
    }

    #[test]
    fn join_split_inverse() {
        let a = join(["Assets", "BofA", "Checking"]);
        assert_eq!(a, "Assets:BofA:Checking");
        assert_eq!(split(&a), vec!["Assets", "BofA", "Checking"]);
    }

    #[test]
    fn parent_and_leaf() {
        assert_eq!(parent("Assets:BofA:Checking").as_deref(), Some("Assets:BofA"));
        assert_eq!(parent("Assets").as_deref(), Some(""));
        assert_eq!(parent("").as_deref(), None);
        assert_eq!(leaf("Assets:BofA:Checking").as_deref(), Some("Checking"));
        assert_eq!(leaf(""), None);
    }

    #[test]
    fn sans_root_strips_first() {
        assert_eq!(
            sans_root("Assets:BofA:Checking").as_deref(),
            Some("BofA:Checking")
        );
        assert_eq!(sans_root(""), None);
    }

    #[test]
    fn has_component_whole_match() {
        assert!(has_component("Expenses:Food:Restaurant", "Food"));
        assert!(!has_component("Expenses:Taxes:StateNY", "NY"));
        assert!(has_component("Expenses:Taxes:StateNY", "StateNY"));
    }

    #[test]
    fn commonprefix_basic() {
        let r = commonprefix([
            "Assets:BofA:Checking",
            "Assets:BofA:Savings",
            "Assets:BofA:CD",
        ]);
        assert_eq!(r, "Assets:BofA");
        let r = commonprefix(["Assets:Cash", "Income:Salary"]);
        assert_eq!(r, "");
    }

    #[test]
    fn parents_chain() {
        let v: Vec<String> = parents("Assets:BofA:Checking").collect();
        assert_eq!(v, vec!["Assets:BofA:Checking", "Assets:BofA", "Assets"]);
    }

    #[test]
    fn parent_matcher_predicate() {
        let f = parent_matcher("Assets:BofA");
        assert!(f("Assets:BofA"));
        assert!(f("Assets:BofA:Checking"));
        assert!(!f("Assets:Chase"));
    }

    #[test]
    fn account_transformer_roundtrip() {
        let t = AccountTransformer::new(Some("/".into()));
        let rendered = t.render("Assets:BofA");
        assert_eq!(rendered, "Assets/BofA");
        assert_eq!(t.parse(&rendered), "Assets:BofA");
    }
}
