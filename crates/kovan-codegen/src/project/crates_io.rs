//! The two crates.io requests the dependency manager makes, as pure text
//! (gh:#2185): the addresses, and reading the JSON that comes back. Sending
//! them is the app's job, and only after the user allows the network.

use serde_json::Value;

use super::manifest_edit::Published;

/// One search hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub description: String,
    /// The newest stable version crates.io reports, if any.
    pub newest: Option<String>,
}

/// Whether `name` can be a crate name; it is put into an address.
pub fn is_crate_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The address searching for `query`.
pub fn search_url(query: &str) -> String {
    let mut q = String::new();
    for b in query.trim().bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' {
            q.push(b as char);
        } else {
            q.push_str(&format!("%{b:02X}"));
        }
    }
    format!("https://crates.io/api/v1/crates?q={q}&per_page=20")
}

/// The address listing the versions of `name`; `None` if it is not a crate
/// name.
pub fn versions_url(name: &str) -> Option<String> {
    is_crate_name(name).then(|| format!("https://crates.io/api/v1/crates/{name}/versions"))
}

fn array(json: &str, field: &str) -> Result<Vec<Value>, String> {
    let value: Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(e) => return Err(format!("crates.io sent something unreadable: {e}")),
    };
    match value.get(field).and_then(Value::as_array) {
        Some(a) => Ok(a.clone()),
        None => Err(format!("crates.io sent no `{field}` list")),
    }
}

fn text(v: &Value, field: &str) -> Option<String> {
    v.get(field).and_then(Value::as_str).map(str::to_string)
}

/// The hits in a search reply.
pub fn parse_search(json: &str) -> Result<Vec<Found>, String> {
    let hits = match array(json, "crates") {
        Ok(a) => a,
        Err(e) => return Err(e),
    };
    Ok(hits
        .iter()
        .filter_map(|c| {
            let name = text(c, "name").filter(|n| is_crate_name(n))?;
            Some(Found { name, description: text(c, "description").unwrap_or_default().trim().to_string(), newest: text(c, "max_stable_version") })
        })
        .collect())
}

/// Whether `version` of the crate in a versions reply has a `std` feature.
pub fn has_std_feature_in(json: &str, version: &str) -> bool {
    array(json, "versions").is_ok_and(|all| {
        all.iter().any(|v| text(v, "num").as_deref() == Some(version) && v.get("features").and_then(|f| f.get("std")).is_some())
    })
}

/// The versions in a versions reply.
pub fn parse_versions(json: &str) -> Result<Vec<Published>, String> {
    let versions = match array(json, "versions") {
        Ok(a) => a,
        Err(e) => return Err(e),
    };
    Ok(versions
        .iter()
        .filter_map(|v| Some(Published { version: text(v, "num")?, yanked: v.get("yanked").and_then(Value::as_bool).unwrap_or(false) }))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::manifest_edit::select_version;
    use super::*;

    // Shapes as crates.io sent them on 2026-12-22, cut down.
    const SEARCH: &str = r#"{"crates":[{"id":"uom","name":"uom","versions":null,"max_stable_version":"0.38.0","description":"Units of measurement\n"},{"name":"x y","description":null}],"meta":{"total":2}}"#;
    const VERSIONS: &str = r#"{"versions":[{"num":"0.39.0-beta.1","yanked":false},{"num":"0.38.0","yanked":false},{"num":"0.40.0","yanked":true},{"num":"0.9.0","yanked":false}]}"#;

    #[test]
    fn search_and_versions_parse_from_crates_io_json() {
        let found = match parse_search(SEARCH) {
            Ok(f) => f,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(found, [Found { name: "uom".to_string(), description: "Units of measurement".to_string(), newest: Some("0.38.0".to_string()) }]);
        match parse_versions(VERSIONS) {
            Ok(v) => assert_eq!(select_version(&v).as_deref(), Some("0.38.0")),
            Err(e) => panic!("{e}"),
        }
        let with = r#"{"versions":[{"num":"1.0.0","features":{"std":[]}},{"num":"0.9.0","features":{}}]}"#;
        assert!(has_std_feature_in(with, "1.0.0") && !has_std_feature_in(with, "0.9.0"));
        assert!(parse_search("<html>").is_err());
        assert!(parse_versions("{}").is_err());
        assert_eq!(search_url(" serde json&x "), "https://crates.io/api/v1/crates?q=serde%20json%26x&per_page=20");
        assert_eq!(versions_url("a/../b"), None);
    }
}
