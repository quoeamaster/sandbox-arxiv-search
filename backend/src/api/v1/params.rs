//! Query-string parsing and validation for `GET /api/v1/search` (sub-PRD #4 §3, E1–E6).
//! Pure: takes decoded `(key, value)` pairs, so it's unit-testable without HTTP.

use std::borrow::Cow;

use crate::api::error::ApiError;

pub const DEFAULT_SIZE: u32 = 20;
pub const MAX_SIZE: u32 = 100;
/// ES `index.max_result_window`: `page × size` may not go past it (E2).
pub const MAX_WINDOW: u32 = 10_000;

const KNOWN: [&str; 10] = [
    "q", "operator", "category", "from", "to", "author", "license", "sort", "page", "size",
];

/// How the words of `q` combine (A1, hub Q18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    /// Every word must match, somewhere across the searched fields (default).
    And,
    /// Any word may match.
    Or,
}

impl Operator {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::And => "and",
            Self::Or => "or",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// `_score` (default when `q` is set).
    Relevance,
    /// Newest `update_date` first (default without `q`, E1).
    Date,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchParams {
    pub q: Option<String>,
    /// Applies only when `q` is set (E14).
    pub operator: Operator,
    pub categories: Vec<String>,
    /// Inclusive `YYYY-MM-DD` bounds on `update_date`.
    pub from: Option<String>,
    pub to: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub sort: Sort,
    /// 1-based.
    pub page: u32,
    pub size: u32,
}

impl SearchParams {
    /// ES `from` offset.
    pub fn offset(&self) -> u32 {
        (self.page - 1) * self.size
    }
}

/// Parses a raw query string (`a=1&b=2`, percent-decoded here).
pub fn parse_query(raw: Option<&str>) -> Result<SearchParams, ApiError> {
    parse(form_urlencoded::parse(raw.unwrap_or("").as_bytes()))
}

pub fn parse<'a>(
    pairs: impl IntoIterator<Item = (Cow<'a, str>, Cow<'a, str>)>,
) -> Result<SearchParams, ApiError> {
    let mut q = None;
    let mut categories = Vec::new();
    let (mut from, mut to, mut author, mut license) = (None, None, None, None);
    let (mut sort, mut page, mut size, mut operator) = (None, None, None, None);

    for (key, value) in pairs {
        let key = key.as_ref();
        if !KNOWN.contains(&key) {
            return Err(bad(format!(
                "unknown parameter `{key}`; allowed: {}",
                KNOWN.join(", ")
            )));
        }
        let value = value.trim();
        if key == "category" {
            if !value.is_empty() {
                categories.push(value.to_owned());
            }
            continue;
        }
        let slot = match key {
            "q" => &mut q,
            "from" => &mut from,
            "to" => &mut to,
            "author" => &mut author,
            "license" => &mut license,
            "sort" => &mut sort,
            "operator" => &mut operator,
            "page" => &mut page,
            _ => &mut size,
        };
        if slot.is_some() {
            return Err(bad(format!("parameter `{key}` is given more than once")));
        }
        // Empty values count as unset, but still count for "more than once".
        *slot = Some(value.to_owned());
    }
    let non_empty = |v: Option<String>| v.filter(|s| !s.is_empty());
    let q = non_empty(q);

    if let Some(d) = from.as_deref().filter(|d| !d.is_empty()) {
        check_date("from", d)?;
    }
    if let Some(d) = to.as_deref().filter(|d| !d.is_empty()) {
        check_date("to", d)?;
    }
    let (from, to) = (non_empty(from), non_empty(to));
    if let (Some(f), Some(t)) = (&from, &to) {
        // Fixed-width YYYY-MM-DD compares correctly as a string.
        if f > t {
            return Err(bad(format!("`from` ({f}) is after `to` ({t})")));
        }
    }

    // E13: lowercase `and` / `or` only.
    let operator = match non_empty(operator).as_deref() {
        None | Some("and") => Operator::And,
        Some("or") => Operator::Or,
        Some(other) => {
            return Err(bad(format!(
                "`operator` must be `and` or `or`, got `{other}`"
            )));
        }
    };

    let sort = match non_empty(sort).as_deref() {
        None if q.is_some() => Sort::Relevance,
        None => Sort::Date,
        Some("relevance") => Sort::Relevance,
        Some("date") => Sort::Date,
        Some(other) => {
            return Err(bad(format!(
                "`sort` must be `relevance` or `date`, got `{other}`"
            )));
        }
    };

    let page = parse_int("page", non_empty(page), 1)?;
    let size = parse_int("size", non_empty(size), DEFAULT_SIZE)?;
    if page < 1 {
        return Err(bad("`page` must be at least 1".to_owned()));
    }
    if !(1..=MAX_SIZE).contains(&size) {
        return Err(bad(format!("`size` must be between 1 and {MAX_SIZE}")));
    }
    if u64::from(page) * u64::from(size) > u64::from(MAX_WINDOW) {
        return Err(bad(format!(
            "page {page} × size {size} is past the first {MAX_WINDOW} results; \
             the last page for size {size} is {}",
            MAX_WINDOW / size
        )));
    }

    Ok(SearchParams {
        q,
        operator,
        categories,
        from,
        to,
        author: non_empty(author),
        license: non_empty(license),
        sort,
        page,
        size,
    })
}

fn bad(message: String) -> ApiError {
    ApiError::BadRequest(message)
}

fn parse_int(name: &str, value: Option<String>, default: u32) -> Result<u32, ApiError> {
    match value {
        None => Ok(default),
        Some(v) => v
            .parse::<u32>()
            .map_err(|_| bad(format!("`{name}` must be a positive integer, got `{v}`"))),
    }
}

/// `YYYY-MM-DD` with a real month and day (leap years included).
fn check_date(name: &str, value: &str) -> Result<(), ApiError> {
    let err = || bad(format!("`{name}` must be a date YYYY-MM-DD, got `{value}`"));
    let b = value.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    let shape_ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && digits(0..4)
        && digits(5..7)
        && digits(8..10);
    if !shape_ok {
        return Err(err());
    }
    let num = |r: std::ops::Range<usize>| value[r].parse::<u32>().unwrap_or(0);
    let (year, month, day) = (num(0..4), num(5..7), num(8..10));
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err(err()),
    };
    if day < 1 || day > days {
        return Err(err());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(raw: &str) -> Result<SearchParams, ApiError> {
        parse_query(Some(raw))
    }

    fn bad_msg(raw: &str) -> String {
        match p(raw) {
            Err(ApiError::BadRequest(m)) => m,
            other => panic!("{raw}: expected 400, got {other:?}"),
        }
    }

    // U1: defaults
    #[test]
    fn defaults_without_params() {
        let s = parse_query(None).unwrap();
        assert_eq!(s.q, None);
        assert!(s.categories.is_empty());
        assert_eq!((s.page, s.size, s.offset()), (1, DEFAULT_SIZE, 0));
        assert_eq!(s.sort, Sort::Date, "E1: no q → date sort");
    }

    #[test]
    fn q_sets_relevance_by_default_and_sort_overrides() {
        assert_eq!(p("q=quantum").unwrap().sort, Sort::Relevance);
        assert_eq!(p("q=quantum&sort=date").unwrap().sort, Sort::Date);
        assert_eq!(p("sort=relevance").unwrap().sort, Sort::Relevance);
        assert!(bad_msg("sort=title").contains("`sort`"));
    }

    #[test]
    fn values_are_percent_decoded_and_trimmed() {
        let s = p("q=%20dark+matter%20&author=Hawking%2C+S").unwrap();
        assert_eq!(s.q.as_deref(), Some("dark matter"));
        assert_eq!(s.author.as_deref(), Some("Hawking, S"));
    }

    #[test]
    fn empty_values_are_unset() {
        let s = p("q=&category=&from=&license=&page=&size=").unwrap();
        assert_eq!(s, parse_query(None).unwrap());
    }

    #[test]
    fn repeated_category_collects_all() {
        let s = p("category=cs.AI&category=cs.LG").unwrap();
        assert_eq!(s.categories, ["cs.AI", "cs.LG"]);
    }

    #[test]
    fn other_repeated_params_are_rejected() {
        assert!(bad_msg("q=a&q=b").contains("more than once"));
        assert!(bad_msg("page=1&page=2").contains("more than once"));
    }

    // U1 / A1 / E13: operator
    #[test]
    fn operator_default_and_or_and_invalid() {
        assert_eq!(p("q=a+b").unwrap().operator, Operator::And);
        assert_eq!(p("q=a+b&operator=and").unwrap().operator, Operator::And);
        assert_eq!(p("q=a+b&operator=or").unwrap().operator, Operator::Or);
        assert_eq!(
            p("q=a+b&operator=").unwrap().operator,
            Operator::And,
            "empty = default"
        );
        for bad in ["AND", "Or", "xor", "&&"] {
            let m = bad_msg(&format!(
                "q=a&operator={}",
                form_urlencoded::byte_serialize(bad.as_bytes()).collect::<String>()
            ));
            assert!(m.contains("`operator` must be `and` or `or`"), "{bad}: {m}");
        }
        assert!(bad_msg("q=a&operator=and&operator=or").contains("more than once"));
        // E14: accepted without q (ignored later)
        assert_eq!(p("operator=or").unwrap().operator, Operator::Or);
        assert_eq!(Operator::And.as_str(), "and");
        assert_eq!(Operator::Or.as_str(), "or");
    }

    // E6
    #[test]
    fn unknown_param_is_rejected() {
        assert!(bad_msg("qq=quantum").contains("unknown parameter `qq`"));
    }

    // E3
    #[test]
    fn page_and_size_bounds() {
        let s = p("page=3&size=50").unwrap();
        assert_eq!((s.page, s.size, s.offset()), (3, 50, 100));
        assert!(p("size=100").is_ok());
        assert!(bad_msg("size=101").contains("between 1 and 100"));
        assert!(bad_msg("size=0").contains("between 1 and 100"));
        assert!(bad_msg("page=0").contains("at least 1"));
        assert!(bad_msg("page=-1").contains("positive integer"));
        assert!(bad_msg("size=ten").contains("positive integer"));
    }

    // E2
    #[test]
    fn result_window_is_capped() {
        assert!(p("page=500&size=20").is_ok(), "exactly 10,000");
        let m = bad_msg("page=501&size=20");
        assert!(m.contains("last page for size 20 is 500"), "{m}");
        let m = bad_msg("page=4294967295&size=100");
        assert!(m.contains("last page for size 100 is 100"), "{m}");
    }

    // E4
    #[test]
    fn dates_are_validated() {
        let s = p("from=2020-01-01&to=2020-12-31").unwrap();
        assert_eq!(s.from.as_deref(), Some("2020-01-01"));
        assert_eq!(s.to.as_deref(), Some("2020-12-31"));
        assert!(p("from=2024-02-29").is_ok(), "leap day");
        assert!(p("from=2020-01-01&to=2020-01-01").is_ok(), "same day");
        for bad in [
            "2023-02-29",
            "2020-13-01",
            "2020-00-10",
            "2020-04-31",
            "2020-1-1",
            "20200101",
            "2020/01/01",
            "abcd-ef-gh",
        ] {
            assert!(
                bad_msg(&format!("from={bad}")).contains("YYYY-MM-DD"),
                "{bad}"
            );
        }
        assert!(bad_msg("from=2021-01-01&to=2020-01-01").contains("is after"));
    }

    // E7 starts here: Lucene syntax is kept as typed
    #[test]
    fn lucene_syntax_is_kept_as_typed() {
        let s = p("q=title%3Afoo+AND+%22bar*").unwrap();
        assert_eq!(s.q.as_deref(), Some("title:foo AND \"bar*"));
    }
}
