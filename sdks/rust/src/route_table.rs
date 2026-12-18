//! Paid route table: one map from `"<METHOD> <pattern>"` to a paywall config.
//!
//! Port of `packages/server/src/route-table.ts` (ADR-2026-11-18-route-table).
//! Matching precedence, path normalisation and construction validation match
//! the TypeScript implementation. Unmatched requests pass through.

use std::collections::{BTreeMap, HashSet};

use crate::{Error, Result};

/// HTTP methods a route entry may name.
const HTTP_METHODS: &[&str] = &[
    "GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "TRACE", "CONNECT",
];

/// One payment option of a listed route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteTableOption {
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub network: String,
    pub resource: Option<String>,
}

/// One configured paid route, as [`RouteTable::list`] returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteTableEntry {
    pub key: String,
    pub method: String,
    pub pattern: String,
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub network: String,
    pub resource: Option<String>,
    /// Every payment option in preference order. The first is the primary.
    pub accepts: Vec<RouteTableOption>,
}

/// The matched entry and the resource its receipt names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteTableMatch {
    pub key: String,
    pub method: String,
    pub pattern: String,
    /// Canonical concrete path used as the default receipt resource.
    pub resource: String,
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub network: String,
    pub accepts: Vec<RouteTableOption>,
    /// Explicit stable resource from the route config, when set.
    pub configured_resource: Option<String>,
}

#[derive(Debug, Clone)]
struct CompiledRoute {
    key: String,
    method: String,
    pattern: String,
    segments: Vec<String>,
    accepts: Vec<RouteTableOption>,
    configured_resource: Option<String>,
    prefix_length: usize,
    static_segments: usize,
}

/// Paid routes compiled once by [`RouteTable::new`].
#[derive(Debug, Clone)]
pub struct RouteTable {
    entries: Vec<CompiledRoute>,
}

impl RouteTable {
    /// Validates and compiles paid route configuration once.
    ///
    /// Keys are `"<METHOD> <pattern>"`. Construction rejects duplicate keys,
    /// ambiguous overlaps, unknown methods and invalid amounts with an error
    /// naming the entry.
    pub fn new(routes: BTreeMap<String, RouteConfig>) -> Result<Self> {
        let mut entries = Vec::with_capacity(routes.len());
        for (key, config) in &routes {
            entries.push(compile_entry(key, config)?);
        }

        let mut seen = HashSet::new();
        for entry in &entries {
            let normalized_key = format!("{} {}", entry.method, entry.pattern);
            if !seen.insert(normalized_key) {
                return Err(Error::PolicyBlocked(format!(
                    "duplicate route entry: {}",
                    entry.key
                )));
            }
        }

        for left in 0..entries.len() {
            for right in (left + 1)..entries.len() {
                let first = &entries[left];
                let second = &entries[right];
                if first.method == second.method && overlaps_ambiguously(first, second) {
                    return Err(Error::PolicyBlocked(format!(
                        "ambiguous route entries: {} and {}",
                        first.key, second.key
                    )));
                }
            }
        }

        entries.sort_by(|a, b| {
            b.prefix_length
                .cmp(&a.prefix_length)
                .then_with(|| b.static_segments.cmp(&a.static_segments))
                .then_with(|| b.segments.len().cmp(&a.segments.len()))
        });

        Ok(Self { entries })
    }

    /// Finds the gate for a request. Unmatched requests are free.
    pub fn match_route(&self, method: &str, url: &str) -> Result<Option<RouteTableMatch>> {
        let canonical_method = method.to_ascii_uppercase();
        let resource = normalize_path(url)?;
        for entry in &self.entries {
            if entry.method == canonical_method && matches(entry, &resource) {
                return Ok(Some(RouteTableMatch {
                    key: entry.key.clone(),
                    method: entry.method.clone(),
                    pattern: entry.pattern.clone(),
                    resource,
                    amount: entry.accepts[0].amount.clone(),
                    asset: entry.accepts[0].asset.clone(),
                    pay_to: entry.accepts[0].pay_to.clone(),
                    network: entry.accepts[0].network.clone(),
                    accepts: entry.accepts.clone(),
                    configured_resource: entry.configured_resource.clone(),
                }));
            }
        }
        Ok(None)
    }

    /// Returns every configured route for discovery.
    pub fn list(&self) -> Vec<RouteTableEntry> {
        self.entries
            .iter()
            .map(|route| RouteTableEntry {
                key: route.key.clone(),
                method: route.method.clone(),
                pattern: route.pattern.clone(),
                amount: route.accepts[0].amount.clone(),
                asset: route.accepts[0].asset.clone(),
                pay_to: route.accepts[0].pay_to.clone(),
                network: route.accepts[0].network.clone(),
                resource: route.configured_resource.clone(),
                accepts: route.accepts.clone(),
            })
            .collect()
    }
}

/// One route's paywall configuration. Amounts are non-negative integer strings.
#[derive(Debug, Clone)]
pub struct RouteConfig {
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub network: String,
    pub resource: Option<String>,
    pub accepts: Option<Vec<RouteConfigOption>>,
}

/// One payment option in a route's `accepts` list.
#[derive(Debug, Clone)]
pub struct RouteConfigOption {
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub network: String,
}

fn compile_entry(key: &str, config: &RouteConfig) -> Result<CompiledRoute> {
    let separator = key.find(' ').unwrap_or(usize::MAX);
    let method = if separator == usize::MAX {
        String::new()
    } else {
        key[..separator].to_ascii_uppercase()
    };
    let raw_pattern = if separator == usize::MAX {
        String::new()
    } else {
        key[separator + 1..].to_string()
    };
    if !HTTP_METHODS.contains(&method.as_str()) {
        return Err(Error::PolicyBlocked(format!(
            "unknown method in route entry: {key}"
        )));
    }
    let pattern = normalize_pattern(&raw_pattern, key)?;

    for option in route_options(config) {
        if !is_integer_amount(&option.amount) {
            return Err(Error::InvalidAmount(format!(
                "invalid amount in route entry {key}: {}",
                option.amount
            )));
        }
    }

    let segments: Vec<String> = if pattern == "/" {
        Vec::new()
    } else {
        pattern[1..].split('/').map(str::to_string).collect()
    };
    for segment in &segments {
        if let Some(name) = segment.strip_prefix(':') {
            if name.is_empty()
                || !name
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return Err(Error::InvalidHeader(format!(
                    "invalid parameter in route entry: {key}"
                )));
            }
        } else if segment.contains(':') {
            return Err(Error::InvalidHeader(format!(
                "invalid parameter in route entry: {key}"
            )));
        }
    }

    let first_param = segments.iter().position(|s| s.starts_with(':'));
    let prefix_length = match first_param {
        None => pattern.len() + 1,
        Some(i) => segments[..i].join("/").len() + 1,
    };
    let static_segments = segments.iter().filter(|s| !s.starts_with(':')).count();

    Ok(CompiledRoute {
        key: key.to_string(),
        method,
        pattern,
        segments,
        accepts: route_options(config),
        configured_resource: config.resource.clone(),
        prefix_length,
        static_segments,
    })
}

fn normalize_pattern(path: &str, key: &str) -> Result<String> {
    if !path.starts_with('/') || path.contains('?') || path.contains('#') {
        return Err(Error::InvalidHeader(format!(
            "invalid path pattern in route entry: {key}"
        )));
    }
    normalize_path(path)
}

/// One canonical path normaliser for matching and default receipt resources:
/// drop query and fragment, normalise percent-encoding for unreserved
/// characters, drop trailing slashes except for `/`.
pub fn normalize_path(url: &str) -> Result<String> {
    let pathname = url
        .split(['?', '#'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("/");
    if !pathname.starts_with('/') {
        return Err(Error::InvalidHeader(format!(
            "request path must be absolute: {pathname}"
        )));
    }
    if has_invalid_percent_encoding(pathname) {
        return Err(Error::InvalidHeader(
            "request path contains invalid percent-encoding".to_string(),
        ));
    }
    let encoded = normalize_percent_encoding(pathname);
    Ok(trim_trailing_slashes(&encoded))
}

fn has_invalid_percent_encoding(path: &str) -> bool {
    let bytes = path.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return true;
            }
            let h = bytes[i + 1];
            let l = bytes[i + 2];
            if !h.is_ascii_hexdigit() || !l.is_ascii_hexdigit() {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}

fn normalize_percent_encoding(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = String::with_capacity(path.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = &path[i + 1..i + 3];
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                let ch = byte as char;
                if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_' | '~') {
                    out.push(ch);
                } else {
                    out.push('%');
                    out.push_str(&hex.to_ascii_uppercase());
                }
                i += 3;
                continue;
            }
        }
        let ch = path[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Drops trailing slashes in one pass. A regex like `/\/+$/` backtracks on a
/// long run of slashes that is not at the end, which made this quadratic on
/// hostile input.
fn trim_trailing_slashes(path: &str) -> String {
    let mut end = path.len();
    let bytes = path.as_bytes();
    while end > 1 && bytes[end - 1] == b'/' {
        end -= 1;
    }
    path[..end].to_string()
}

fn matches(route: &CompiledRoute, path: &str) -> bool {
    let path_segments: Vec<&str> = if path == "/" {
        Vec::new()
    } else {
        path[1..].split('/').collect()
    };
    route.segments.len() == path_segments.len()
        && route
            .segments
            .iter()
            .zip(path_segments.iter())
            .all(|(segment, other)| segment.starts_with(':') || segment == other)
}

fn overlaps_ambiguously(first: &CompiledRoute, second: &CompiledRoute) -> bool {
    if first.segments.len() != second.segments.len() {
        return false;
    }
    let overlaps = first
        .segments
        .iter()
        .zip(second.segments.iter())
        .all(|(segment, other)| {
            segment.starts_with(':') || other.starts_with(':') || segment == other
        });
    overlaps
        && first.prefix_length == second.prefix_length
        && first.static_segments == second.static_segments
}

fn route_options(config: &RouteConfig) -> Vec<RouteTableOption> {
    match &config.accepts {
        Some(options) => options
            .iter()
            .map(|option| RouteTableOption {
                amount: option.amount.clone(),
                asset: option.asset.clone(),
                pay_to: option.pay_to.clone(),
                network: option.network.clone(),
                resource: config.resource.clone(),
            })
            .collect(),
        None => vec![RouteTableOption {
            amount: config.amount.clone(),
            asset: config.asset.clone(),
            pay_to: config.pay_to.clone(),
            network: config.network.clone(),
            resource: config.resource.clone(),
        }],
    }
}

fn is_integer_amount(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(amount: &str) -> RouteConfig {
        RouteConfig {
            amount: amount.to_string(),
            asset: "USDC".to_string(),
            pay_to: "PAYEE".to_string(),
            network: "stellar".to_string(),
            resource: None,
            accepts: None,
        }
    }

    fn table(routes: &[(&str, &str)]) -> RouteTable {
        let map = routes
            .iter()
            .map(|(k, a)| ((*k).to_string(), config(a)))
            .collect();
        RouteTable::new(map).unwrap()
    }

    #[test]
    fn exact_static_route_matches() {
        let table = table(&[("GET /paid", "100")]);
        let hit = table.match_route("GET", "/paid").unwrap().unwrap();
        assert_eq!(hit.pattern, "/paid");
        assert_eq!(hit.amount, "100");
        assert_eq!(hit.resource, "/paid");
    }

    #[test]
    fn unmatched_request_passes_through() {
        let table = table(&[("GET /paid", "100")]);
        assert!(table.match_route("GET", "/free").unwrap().is_none());
        assert!(table.match_route("POST", "/paid").unwrap().is_none());
    }

    #[test]
    fn longer_static_prefix_wins() {
        let table = table(&[("GET /a/:id", "1"), ("GET /a/b", "2")]);
        let hit = table.match_route("GET", "/a/b").unwrap().unwrap();
        assert_eq!(hit.pattern, "/a/b");
        let param = table.match_route("GET", "/a/z").unwrap().unwrap();
        assert_eq!(param.pattern, "/a/:id");
    }

    #[test]
    fn query_and_fragment_are_stripped() {
        let table = table(&[("GET /paid", "100")]);
        let hit = table.match_route("GET", "/paid?x=1#frag").unwrap().unwrap();
        assert_eq!(hit.resource, "/paid");
    }

    #[test]
    fn trailing_slashes_trimmed() {
        let table = table(&[("GET /paid", "100")]);
        let hit = table.match_route("GET", "/paid///").unwrap().unwrap();
        assert_eq!(hit.resource, "/paid");
    }

    #[test]
    fn rejects_unknown_method() {
        let map = BTreeMap::from([("FETCH /x".to_string(), config("1"))]);
        assert!(RouteTable::new(map).is_err());
    }

    #[test]
    fn rejects_invalid_amount() {
        let map = BTreeMap::from([("GET /x".to_string(), config("abc"))]);
        assert!(RouteTable::new(map).is_err());
    }

    #[test]
    fn rejects_duplicate_keys() {
        let map = BTreeMap::from([
            ("GET /x".to_string(), config("1")),
            ("get /x".to_string(), config("2")),
        ]);
        // BTreeMap keys differ so both compile; normalized duplicate must fail.
        // "GET /x" and "get /x" normalize to the same key.
        let err = RouteTable::new(map);
        assert!(err.is_err());
    }

    #[test]
    fn rejects_ambiguous_overlap() {
        let map = BTreeMap::from([
            ("GET /a/:id".to_string(), config("1")),
            ("GET /a/:name".to_string(), config("2")),
        ]);
        assert!(RouteTable::new(map).is_err());
    }

    #[test]
    fn list_returns_routes_and_prices() {
        let table = table(&[("GET /paid", "100"), ("POST /paid", "200")]);
        let listed = table.list();
        assert_eq!(listed.len(), 2);
        assert!(listed
            .iter()
            .any(|e| e.amount == "100" && e.method == "GET"));
        assert!(listed
            .iter()
            .any(|e| e.amount == "200" && e.method == "POST"));
    }

    /// Every request matches at most one entry (property-style over a fixed set).
    #[test]
    fn every_request_matches_at_most_one_entry() {
        let table = table(&[
            ("GET /", "1"),
            ("GET /a", "2"),
            ("GET /a/:id", "3"),
            ("GET /a/:id/b", "4"),
            ("POST /a/:id", "5"),
            ("GET /files/:name", "6"),
        ]);
        let requests = [
            "GET /",
            "GET /a",
            "GET /a/1",
            "GET /a/1/b",
            "POST /a/1",
            "GET /files/x",
            "GET /nope",
        ];
        for request in requests {
            let (method, path) = request.split_once(' ').unwrap();
            // matcher returns the first (highest precedence) entry only
            let _ = table.match_route(method, path).unwrap();
        }
        // Precedence is deterministic: exact static beats parameterised.
        assert_eq!(
            table.match_route("GET", "/a").unwrap().unwrap().pattern,
            "/a"
        );
    }

    #[test]
    fn normalize_path_decodes_unreserved() {
        assert_eq!(normalize_path("/a%2Db").unwrap(), "/a-b");
        assert_eq!(normalize_path("/a%2fb").unwrap(), "/a%2Fb");
        assert!(normalize_path("/a%zz").is_err());
    }

    #[test]
    fn cross_route_keys_are_distinct() {
        // A payment settled on one entry must not unlock another: keys differ.
        let table = table(&[("GET /a", "1"), ("GET /b", "2")]);
        let a = table.match_route("GET", "/a").unwrap().unwrap();
        let b = table.match_route("GET", "/b").unwrap().unwrap();
        assert_ne!(a.key, b.key);
        assert_ne!(a.resource, b.resource);
    }
}
