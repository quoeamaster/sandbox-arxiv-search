//! Heavy / Light load mode: `refresh_interval` of the alias write index (PRD §3 "Load mode").

use elasticsearch::Elasticsearch;
use elasticsearch::http::Method;
use serde_json::{Value, json};

use super::es_request;
use super::report::{LoadMode, Warnings};
use crate::es::ALIAS;

/// Exact text of the warning when a run finds `refresh_interval: -1` left over.
pub const STALE_WARNING: &str = "refresh_interval = -1, reset to default (1s)";

/// What [`restore`] must undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshGuard {
    pub index: String,
    /// `Some(previous)` when Heavy mode changed the setting; `previous = None` = ES default.
    pub restore_to: Option<Option<String>>,
}

/// The index the alias writes to: the one with `is_write_index: true`, or the only one.
pub fn pick_write_index(aliases: &Value, alias: &str) -> Result<String, String> {
    let map = aliases
        .as_object()
        .filter(|m| !m.is_empty())
        .ok_or_else(|| format!("alias `{alias}` does not exist"))?;
    let is_write = |v: &Value| v["aliases"][alias]["is_write_index"].as_bool() == Some(true);
    if let Some((index, _)) = map.iter().find(|(_, v)| is_write(v)) {
        return Ok(index.clone());
    }
    match map.keys().collect::<Vec<_>>().as_slice() {
        [only] => Ok((*only).clone()),
        many => Err(format!(
            "alias `{alias}` points to {} indices and none is the write index",
            many.len()
        )),
    }
}

/// `index.refresh_interval` from a `?flat_settings=true` settings response (`None` = not set).
pub fn read_refresh(settings: &Value, index: &str) -> Option<String> {
    settings[index]["settings"]["index.refresh_interval"]
        .as_str()
        .map(str::to_owned)
}

/// The body that sets `refresh_interval`; `None` resets it to the ES default (1s).
pub fn refresh_body(value: Option<&str>) -> Value {
    json!({"index": {"refresh_interval": value}})
}

async fn get_json(es: &Elasticsearch, path: &str) -> Result<Value, String> {
    let (status, body) = es_request(es, Method::Get, path, None).await?;
    if !(200..300).contains(&status) {
        return Err(format!(
            "GET {path} returned HTTP {status}: {}",
            String::from_utf8_lossy(&body)
        ));
    }
    serde_json::from_slice(&body).map_err(|e| format!("GET {path}: unreadable response: {e}"))
}

async fn set_refresh(es: &Elasticsearch, index: &str, value: Option<&str>) -> Result<(), String> {
    let path = format!("/{index}/_settings");
    let (status, body) = es_request(
        es,
        Method::Put,
        &path,
        Some(refresh_body(value).to_string()),
    )
    .await?;
    if !(200..300).contains(&status) {
        return Err(format!(
            "PUT {path} returned HTTP {status}: {}",
            String::from_utf8_lossy(&body)
        ));
    }
    Ok(())
}

/// Before the load: reset a stale `-1` (every mode), then in Heavy mode disable refresh.
pub async fn prepare(
    es: &Elasticsearch,
    mode: LoadMode,
    warnings: &mut Warnings,
) -> Result<RefreshGuard, String> {
    let index = pick_write_index(&get_json(es, &format!("/_alias/{ALIAS}")).await?, ALIAS)?;
    let settings = get_json(
        es,
        &format!("/{index}/_settings/index.refresh_interval?flat_settings=true"),
    )
    .await?;
    let mut current = read_refresh(&settings, &index);

    if current.as_deref() == Some("-1") {
        set_refresh(es, &index, None).await?;
        warnings.push(STALE_WARNING);
        current = None;
    }

    let restore_to = match mode {
        LoadMode::Light => None,
        LoadMode::Heavy => {
            set_refresh(es, &index, Some("-1")).await?;
            tracing::info!(%index, "heavy mode: refresh_interval = -1 during the load");
            Some(current)
        }
    };
    Ok(RefreshGuard { index, restore_to })
}

/// After the load (also after abort / interrupt): put Heavy mode's change back.
/// A failure is not fatal: it becomes a warning, and the next run resets the setting.
pub async fn restore(es: &Elasticsearch, guard: &RefreshGuard, warnings: &mut Warnings) {
    let Some(previous) = &guard.restore_to else {
        return;
    };
    match set_refresh(es, &guard.index, previous.as_deref()).await {
        Ok(()) => tracing::info!(
            index = %guard.index,
            refresh_interval = previous.as_deref().unwrap_or("default (1s)"),
            "refresh_interval restored"
        ),
        Err(e) => warnings.push(format!(
            "could not restore refresh_interval on {}: {e}; the next ingest run resets it",
            guard.index
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_index_is_the_flagged_one_or_the_only_one() {
        let two = json!({
            "arxiv-v1": {"aliases": {"arxiv": {}}},
            "arxiv-v2": {"aliases": {"arxiv": {"is_write_index": true}}}
        });
        assert_eq!(pick_write_index(&two, "arxiv").unwrap(), "arxiv-v2");
        let one = json!({"arxiv-v1": {"aliases": {"arxiv": {}}}});
        assert_eq!(pick_write_index(&one, "arxiv").unwrap(), "arxiv-v1");
        let none = json!({"a": {"aliases": {"arxiv": {}}}, "b": {"aliases": {"arxiv": {}}}});
        assert!(pick_write_index(&none, "arxiv").is_err());
        assert_eq!(
            pick_write_index(&json!({}), "arxiv").unwrap_err(),
            "alias `arxiv` does not exist"
        );
    }

    #[test]
    fn refresh_value_is_read_from_flat_settings() {
        let set = json!({"arxiv-v1": {"settings": {"index.refresh_interval": "-1"}}});
        assert_eq!(read_refresh(&set, "arxiv-v1").as_deref(), Some("-1"));
        assert_eq!(read_refresh(&json!({}), "arxiv-v1"), None);
        assert_eq!(
            read_refresh(&json!({"arxiv-v1": {"settings": {}}}), "arxiv-v1"),
            None
        );
    }

    #[test]
    fn null_resets_to_default() {
        assert_eq!(
            refresh_body(None),
            json!({"index": {"refresh_interval": null}})
        );
        assert_eq!(
            refresh_body(Some("-1")),
            json!({"index": {"refresh_interval": "-1"}})
        );
    }
}
