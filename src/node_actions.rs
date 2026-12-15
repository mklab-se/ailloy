//! Config mutations shared by the configuration commands.
//!
//! These operate directly on a [`Config`] and never prompt, print or save.

use anyhow::{Result, anyhow};

use crate::config::{AiNode, Capability, Config};

/// Insert or replace the node with `id`, auto-assigning it as the default for
/// any of its capabilities that have no default yet.
///
/// Returns the list of capability keys the node became the default for, so the
/// caller can surface it in a status line.
pub fn upsert_node(config: &mut Config, id: String, node: AiNode) -> Vec<String> {
    let caps = node.capabilities.clone();
    config.upsert_node(id.clone(), node);
    let mut became_default = Vec::new();
    for cap in &caps {
        let key = cap.config_key();
        if !config.defaults.contains_key(key) {
            config.defaults.insert(key.to_string(), id.clone());
            became_default.push(key.to_string());
        }
    }
    became_default
}

/// Every place that names `id`, directly or through its alias, rewritten to `new_id`, or dropped
/// when that is `None`. Returns what was touched, for example `default for chat`.
fn repoint(config: &mut Config, id: &str, new_id: Option<&str>) -> Vec<String> {
    let alias = config.nodes.get(id).and_then(|n| n.alias.clone());
    let names_it = |entry: &str| entry == id || alias.as_deref() == Some(entry);
    let mut touched = Vec::new();

    for (cap, entry) in &mut config.defaults {
        if names_it(entry) {
            touched.push(format!("default for {cap}"));
            *entry = new_id.unwrap_or_default().to_string();
        }
    }
    for (cap, list) in &mut config.fallbacks {
        if list.iter().any(|entry| names_it(entry)) {
            touched.push(format!("fallback for {cap}"));
            for entry in list.iter_mut().filter(|entry| names_it(entry)) {
                *entry = new_id.unwrap_or_default().to_string();
            }
            list.retain(|entry| !entry.is_empty());
        }
    }
    config.defaults.retain(|_, entry| !entry.is_empty());
    config.fallbacks.retain(|_, list| !list.is_empty());
    touched
}

/// Delete the node with `id` and every default and fallback that named it, returning those.
///
/// Errors actionably when the node does not exist.
pub fn delete_node(config: &mut Config, id: &str) -> Result<Vec<String>> {
    if !config.nodes.contains_key(id) {
        return Err(anyhow!("no such node '{id}'"));
    }
    let cleared = repoint(config, id, None);
    config.nodes.remove(id);
    Ok(cleared)
}

/// Replace the node `old_id` with `node` under `new_id` (which may be the same), keeping every
/// default and fallback that named it.
pub fn replace_node(config: &mut Config, old_id: &str, new_id: &str, node: AiNode) -> Result<()> {
    if new_id != old_id && config.nodes.contains_key(new_id) {
        return Err(anyhow!(
            "node '{new_id}' already exists; edit or remove that one instead"
        ));
    }
    repoint(config, old_id, Some(new_id));
    config.nodes.remove(old_id);
    config.nodes.insert(new_id.to_string(), node);
    Ok(())
}

/// Stop using the node `id` for the capabilities in `before` that it no longer has: a default or
/// fallback for one would only fail later. Returns what was cleared.
pub fn drop_lost_capabilities(config: &mut Config, id: &str, before: &[Capability]) -> Vec<String> {
    let mut cleared = Vec::new();
    let Some(node) = config.nodes.get(id) else {
        return cleared;
    };
    for cap in before.iter().filter(|cap| !node.has_capability(cap)) {
        let key = cap.config_key();
        if config.defaults.get(key).is_some_and(|entry| entry == id) {
            config.defaults.remove(key);
            cleared.push(format!("default for {key}"));
        }
        if let Some(list) = config.fallbacks.get_mut(key)
            && list.iter().any(|entry| entry == id)
        {
            list.retain(|entry| entry != id);
            cleared.push(format!("fallback for {key}"));
        }
    }
    config.fallbacks.retain(|_, list| !list.is_empty());
    cleared
}

/// Set the default node for a capability key, validating that the node has it.
///
/// Errors actionably when the node is unknown, the capability key is not
/// recognized, or the node lacks that capability.
pub fn set_capability_default(config: &mut Config, cap_key: &str, node_id: &str) -> Result<()> {
    let cap: Capability = cap_key.parse().map_err(|e: String| anyhow!("{e}"))?;
    let node = config
        .nodes
        .get(node_id)
        .ok_or_else(|| anyhow!("no such node '{node_id}'"))?;
    if !node.has_capability(&cap) {
        return Err(anyhow!(
            "node '{node_id}' does not have the '{cap_key}' capability"
        ));
    }
    config
        .defaults
        .insert(cap_key.to_string(), node_id.to_string());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProviderKind;

    fn chat_node() -> AiNode {
        let mut node = AiNode::new(ProviderKind::OpenAi);
        node.model = Some("gpt-5.4".into());
        node.capabilities = vec![Capability::Chat];
        node
    }

    #[test]
    fn upsert_node_inserts_and_auto_defaults() {
        let mut config = Config::default();
        let became = upsert_node(&mut config, "openai/gpt-5.4".into(), chat_node());
        assert!(config.nodes.contains_key("openai/gpt-5.4"));
        assert_eq!(became, vec!["chat".to_string()]);
        assert_eq!(
            config.defaults.get("chat").map(String::as_str),
            Some("openai/gpt-5.4")
        );
    }

    #[test]
    fn upsert_node_does_not_override_existing_default() {
        let mut config = Config::default();
        config.defaults.insert("chat".into(), "other/node".into());
        let became = upsert_node(&mut config, "openai/gpt-5.4".into(), chat_node());
        assert!(became.is_empty(), "existing default preserved");
        assert_eq!(
            config.defaults.get("chat").map(String::as_str),
            Some("other/node")
        );
    }

    #[test]
    fn delete_node_clears_defaults_pointing_at_it() {
        let mut config = Config::default();
        upsert_node(&mut config, "openai/gpt-5.4".into(), chat_node());
        assert!(config.defaults.contains_key("chat"));
        delete_node(&mut config, "openai/gpt-5.4").unwrap();
        assert!(!config.nodes.contains_key("openai/gpt-5.4"));
        assert!(!config.defaults.contains_key("chat"), "default cleaned up");
    }

    #[test]
    fn delete_node_unknown_errors() {
        let mut config = Config::default();
        let err = delete_node(&mut config, "nope").unwrap_err().to_string();
        assert!(err.contains("nope"), "message: {err}");
    }

    #[test]
    fn set_capability_default_validates_capability_presence() {
        let mut config = Config::default();
        config.nodes.insert("openai/gpt-5.4".into(), chat_node());
        // Node has chat but not image.
        set_capability_default(&mut config, "chat", "openai/gpt-5.4").unwrap();
        assert_eq!(
            config.defaults.get("chat").map(String::as_str),
            Some("openai/gpt-5.4")
        );

        let err = set_capability_default(&mut config, "image", "openai/gpt-5.4")
            .unwrap_err()
            .to_string();
        assert!(err.contains("image"), "message: {err}");
    }

    #[test]
    fn set_capability_default_unknown_node_errors() {
        let mut config = Config::default();
        let err = set_capability_default(&mut config, "chat", "nope")
            .unwrap_err()
            .to_string();
        assert!(err.contains("nope"), "message: {err}");
    }

    /// `openai/gpt-5.4` (alias `fast`), named by id, by alias and as a fallback.
    fn config_referring_by_id_and_alias() -> Config {
        let mut config = Config::default();
        let mut node = chat_node();
        node.alias = Some("fast".into());
        config.nodes.insert("openai/gpt-5.4".into(), node);
        config.nodes.insert("other/node".into(), chat_node());
        config
            .defaults
            .insert("chat".into(), "openai/gpt-5.4".into());
        config.defaults.insert("image".into(), "fast".into());
        config.defaults.insert("video".into(), "other/node".into());
        config.fallbacks.insert(
            "eval".into(),
            vec!["other/node".into(), "openai/gpt-5.4".into()],
        );
        config
    }

    #[test]
    fn delete_node_reports_and_clears_every_reference() {
        let mut config = config_referring_by_id_and_alias();
        let cleared = delete_node(&mut config, "openai/gpt-5.4").unwrap();
        assert_eq!(
            cleared,
            ["default for chat", "default for image", "fallback for eval"]
        );
        assert_eq!(config.defaults.len(), 1);
        assert_eq!(config.fallbacks["eval"], ["other/node"]);
    }

    #[test]
    fn replace_node_under_a_new_id_carries_every_reference() {
        let mut config = config_referring_by_id_and_alias();
        let mut node = chat_node();
        node.model = Some("gpt-6".into());
        replace_node(&mut config, "openai/gpt-5.4", "openai/gpt-6", node).unwrap();
        assert!(!config.nodes.contains_key("openai/gpt-5.4"));
        assert_eq!(config.defaults["chat"], "openai/gpt-6");
        assert_eq!(config.defaults["image"], "openai/gpt-6");
        assert_eq!(config.defaults["video"], "other/node");
        assert_eq!(config.fallbacks["eval"], ["other/node", "openai/gpt-6"]);
    }

    #[test]
    fn replace_node_onto_an_existing_id_changes_nothing() {
        let mut config = config_referring_by_id_and_alias();
        let before = config.nodes.clone();
        let err = replace_node(&mut config, "openai/gpt-5.4", "other/node", chat_node())
            .unwrap_err()
            .to_string();
        assert!(err.contains("already exists"), "{err}");
        assert_eq!(config.nodes, before);
        assert_eq!(config.defaults["chat"], "openai/gpt-5.4");
    }

    #[test]
    fn replace_node_in_place_survives_losing_the_alias() {
        let mut config = config_referring_by_id_and_alias();
        replace_node(&mut config, "openai/gpt-5.4", "openai/gpt-5.4", chat_node()).unwrap();
        assert_eq!(config.defaults["image"], "openai/gpt-5.4");
    }
}
