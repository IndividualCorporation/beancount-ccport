//! Port of `beancount/core/data.py::Booking`.

use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Booking {
    Strict,
    StrictWithSize,
    None_,
    Average,
    Fifo,
    Lifo,
    Hifo,
}

impl Booking {
    pub fn as_str(&self) -> &'static str {
        match self {
            Booking::Strict => "STRICT",
            Booking::StrictWithSize => "STRICT_WITH_SIZE",
            Booking::None_ => "NONE",
            Booking::Average => "AVERAGE",
            Booking::Fifo => "FIFO",
            Booking::Lifo => "LIFO",
            Booking::Hifo => "HIFO",
        }
    }
}

impl FromStr for Booking {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "STRICT" => Ok(Booking::Strict),
            "STRICT_WITH_SIZE" => Ok(Booking::StrictWithSize),
            "NONE" => Ok(Booking::None_),
            "AVERAGE" => Ok(Booking::Average),
            "FIFO" => Ok(Booking::Fifo),
            "LIFO" => Ok(Booking::Lifo),
            "HIFO" => Ok(Booking::Hifo),
            other => Err(format!("unknown booking method: {}", other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_variants() {
        for name in [
            "STRICT",
            "STRICT_WITH_SIZE",
            "NONE",
            "AVERAGE",
            "FIFO",
            "LIFO",
            "HIFO",
        ] {
            let b: Booking = name.parse().unwrap();
            assert_eq!(b.as_str(), name);
        }
    }

    #[test]
    fn parse_unknown_fails() {
        assert!("BOGUS".parse::<Booking>().is_err());
    }
}
