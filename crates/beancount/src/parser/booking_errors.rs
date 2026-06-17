//! Booking error types. Mirror the upstream NamedTuples in `beancount/parser/booking*.py`.

/// Opaque meta carrier for booking errors. Mirrors the `meta` slot of upstream
/// directives (a `dict[str, Any]` with `filename`/`lineno`). Pure-Rust booking
/// code stores it as an opaque tag; the PyO3 boundary owns the actual Python
/// dict and threads it back into upstream errors via `booking_convert`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    pub filename: Option<String>,
    pub lineno: Option<u32>,
}

/// Port of `booking_method.AmbiguousMatchError` (NamedTuple).
///
/// Upstream carries `(source: Meta, message: str, entry: Directive)`. The
/// pure-Rust booking pipeline does not yet have a `Directive` type (Group 7+
/// owns the full Transaction port), so the `entry` slot is omitted here and
/// re-attached at the PyO3 boundary when errors are surfaced to Python.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbiguousMatchError {
    pub source: Meta,
    pub message: String,
}

impl AmbiguousMatchError {
    pub fn new(source: Meta, message: impl Into<String>) -> Self {
        Self {
            source,
            message: message.into(),
        }
    }
}

/// Port of `booking_full.ReductionError` (NamedTuple). Raised when a posting
/// reduces an inventory but no matching lot can be found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReductionError {
    pub source: Meta,
    pub message: String,
}

impl ReductionError {
    pub fn new(source: Meta, message: impl Into<String>) -> Self {
        Self {
            source,
            message: message.into(),
        }
    }
}

/// Port of `booking_full.InterpolationError` (NamedTuple). Raised when a
/// posting cannot be interpolated (e.g. too many missing values, or arithmetic
/// inconsistency).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterpolationError {
    pub source: Meta,
    pub message: String,
}

impl InterpolationError {
    pub fn new(source: Meta, message: impl Into<String>) -> Self {
        Self {
            source,
            message: message.into(),
        }
    }
}

/// Port of `booking.BookingError` (NamedTuple).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookingError {
    pub source: Meta,
    pub message: String,
}

impl BookingError {
    pub fn new(source: Meta, message: impl Into<String>) -> Self {
        Self {
            source,
            message: message.into(),
        }
    }
}

/// Sum of all error variants emitted by the booking pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnyBookingError {
    Categorization(super::booking_full::CategorizationError),
    Reduction(ReductionError),
    Ambiguous(AmbiguousMatchError),
    Interpolation(InterpolationError),
    Booking(BookingError),
}
