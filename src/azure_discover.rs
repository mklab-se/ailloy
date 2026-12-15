//! Azure CLI wrappers for discovering subscriptions, resources, and deployments.
//!
//! Gated behind the `config-tui` feature. Wraps the `az` CLI to discover
//! Azure OpenAI and Microsoft Foundry resources.

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::config::{AiNode, Auth, Capability, ProviderKind};

/// An Azure subscription from `az account list`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AzSubscription {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

impl std::fmt::Display for AzSubscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let marker = if self.is_default { " (default)" } else { "" };
        write!(f, "{}{}", self.name, marker)
    }
}

/// An Azure Cognitive Services account from `az cognitiveservices account list`.
#[derive(Debug, Clone, Deserialize)]
pub struct AzCognitiveAccount {
    pub name: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    #[allow(dead_code)] // Deserialized from JSON; used in tests.
    pub kind: String,
    pub properties: Option<AzCognitiveProperties>,
    /// Resource group extracted from the resource ID.
    #[serde(rename = "resourceGroup")]
    pub resource_group: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AzCognitiveProperties {
    pub endpoint: Option<String>,
}

impl std::fmt::Display for AzCognitiveAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.location)
    }
}

impl AzCognitiveAccount {
    pub fn endpoint(&self) -> Option<&str> {
        self.properties.as_ref()?.endpoint.as_deref()
    }
}

/// A deployment on an Azure Cognitive Services account.
#[derive(Debug, Clone, Deserialize)]
pub struct AzDeployment {
    pub name: String,
    pub properties: Option<AzDeploymentProperties>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AzDeploymentProperties {
    pub model: Option<AzDeploymentModel>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AzDeploymentModel {
    pub name: Option<String>,
    #[allow(dead_code)] // Deserialized from JSON; used in tests.
    pub version: Option<String>,
}

impl AzDeployment {
    /// The deployed model's name, or the deployment's when Azure does not say.
    pub(crate) fn model_name(&self) -> &str {
        self.properties
            .as_ref()
            .and_then(|p| p.model.as_ref())
            .and_then(|m| m.name.as_deref())
            .unwrap_or(&self.name)
    }
}

impl std::fmt::Display for AzDeployment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let model_info = self
            .properties
            .as_ref()
            .and_then(|p| p.model.as_ref())
            .and_then(|m| m.name.as_deref())
            .unwrap_or("unknown model");
        write!(f, "{} [{}]", self.name, model_info)
    }
}

/// `args` with the subscription and the output format added.
fn scoped(args: &[&str], subscription: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    if let Some(subscription) = subscription {
        args.extend(["--subscription".to_string(), subscription.to_string()]);
    }
    args.extend(["-o".to_string(), "json".to_string()]);
    args
}

/// Run an `az` command and parse its JSON. `command` names it in errors.
async fn az_json<T: serde::de::DeserializeOwned>(command: &str, args: Vec<String>) -> Result<T> {
    let output = tokio::process::Command::new(crate::program::resolve("az"))
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .with_context(|| format!("failed to run '{command}'. Is the Azure CLI installed?"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!(
            "{command} failed: {}. If you are not logged in, run 'az login'",
            stderr.trim().trim_end_matches('.')
        );
    }
    serde_json::from_slice(&output.stdout)
        .with_context(|| format!("failed to parse the output of '{command}'"))
}

/// List enabled Azure subscriptions.
pub async fn list_subscriptions() -> Result<Vec<AzSubscription>> {
    let args = ["account", "list", "--query", "[?state=='Enabled']"];
    az_json("az account list", scoped(&args, None)).await
}

/// Set the active Azure subscription, for every later use of `az` too.
///
/// To only look into a subscription, pass it to [`list_openai_resources_in`],
/// [`list_foundry_resources_in`] and [`list_deployments_in`] instead.
pub async fn set_subscription(subscription_id: &str) -> Result<()> {
    let output = tokio::process::Command::new(crate::program::resolve("az"))
        .args(["account", "set", "-s", subscription_id])
        .output()
        .await
        .context("Failed to run 'az account set'")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("az account set failed: {}", stderr.trim());
    }
    Ok(())
}

/// List Azure OpenAI (Cognitive Services) resources in the current subscription.
pub async fn list_openai_resources() -> Result<Vec<AzCognitiveAccount>> {
    list_openai_resources_in(None).await
}

/// List Azure OpenAI resources in a subscription (id or name), `None` for the current one.
pub async fn list_openai_resources_in(
    subscription: Option<&str>,
) -> Result<Vec<AzCognitiveAccount>> {
    list_accounts("[?kind=='OpenAI']", subscription).await
}

/// List Microsoft Foundry (AI Services) resources in the current subscription.
pub async fn list_foundry_resources() -> Result<Vec<AzCognitiveAccount>> {
    list_foundry_resources_in(None).await
}

/// List Microsoft Foundry resources in a subscription (id or name), `None` for the current one.
pub async fn list_foundry_resources_in(
    subscription: Option<&str>,
) -> Result<Vec<AzCognitiveAccount>> {
    list_accounts("[?kind=='AIServices']", subscription).await
}

async fn list_accounts(query: &str, subscription: Option<&str>) -> Result<Vec<AzCognitiveAccount>> {
    let args = ["cognitiveservices", "account", "list", "--query", query];
    az_json(
        "az cognitiveservices account list",
        scoped(&args, subscription),
    )
    .await
}

/// List deployments on an Azure Cognitive Services (OpenAI) resource.
pub async fn list_deployments(
    resource_group: &str,
    account_name: &str,
) -> Result<Vec<AzDeployment>> {
    list_deployments_in(None, resource_group, account_name).await
}

/// List deployments on a resource in a subscription (id or name), `None` for the current one.
pub async fn list_deployments_in(
    subscription: Option<&str>,
    resource_group: &str,
    account_name: &str,
) -> Result<Vec<AzDeployment>> {
    let args = [
        "cognitiveservices",
        "account",
        "deployment",
        "list",
        "-g",
        resource_group,
        "-n",
        account_name,
    ];
    az_json(
        "az cognitiveservices account deployment list",
        scoped(&args, subscription),
    )
    .await
}

/// The node for a deployment on an Azure OpenAI or Microsoft Foundry resource, with its id.
/// It authenticates with the Azure CLI's login.
pub fn node_for_deployment(
    provider: &ProviderKind,
    resource: &AzCognitiveAccount,
    deployment: &AzDeployment,
) -> Result<(String, AiNode)> {
    let endpoint = resource
        .endpoint()
        .with_context(|| format!("resource '{}' has no endpoint", resource.name))?
        .trim_end_matches('/');
    let mut node = AiNode::new(provider.clone());
    // Both services address a model by its deployment's name.
    match provider {
        ProviderKind::AzureOpenAi => {
            node.endpoint = Some(endpoint.to_string());
            node.deployment = Some(deployment.name.clone());
        }
        ProviderKind::MicrosoftFoundry => {
            node.endpoint =
                Some(endpoint.replace(".cognitiveservices.azure.com", ".services.ai.azure.com"));
            node.model = Some(deployment.name.clone());
        }
        other => anyhow::bail!("{other} has no Azure deployments"),
    }
    node.auth = Some(Auth::AzureCli(true));
    node.capabilities = capabilities_for_deployment(deployment.model_name());
    Ok((format!("{provider}/{}", deployment.name), node))
}

/// Pre-select capabilities for a discovered deployment based on its model
/// name, so discovery doesn't default every deployment to Chat.
///
/// Matching is case-insensitive by prefix/substring: `gpt-image*`/`dall-e*`/
/// `*mai-image*` deployments get [`Capability::Image`], `sora*` deployments get
/// [`Capability::Video`], embedding models (`*embedding*`) get
/// [`Capability::Embedding`], `*microsoft-decision*` deployments get
/// [`Capability::Eval`], and everything else defaults to [`Capability::Chat`].
pub fn capabilities_for_deployment(model_name: &str) -> Vec<Capability> {
    let normalized = model_name.to_ascii_lowercase();
    if normalized.starts_with("gpt-image")
        || normalized.starts_with("dall-e")
        || normalized.contains("mai-image")
    {
        vec![Capability::Image]
    } else if normalized.contains("microsoft-decision") {
        vec![Capability::Eval]
    } else if normalized.starts_with("sora") {
        vec![Capability::Video]
    } else if normalized.contains("embedding") {
        vec![Capability::Embedding]
    } else {
        vec![Capability::Chat]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_subscriptions() {
        let json = r#"[
            {
                "id": "00000000-0000-0000-0000-000000000001",
                "name": "My Subscription",
                "isDefault": true,
                "state": "Enabled"
            },
            {
                "id": "00000000-0000-0000-0000-000000000002",
                "name": "Dev Subscription",
                "isDefault": false,
                "state": "Enabled"
            }
        ]"#;

        let subs: Vec<AzSubscription> = serde_json::from_str(json).unwrap();
        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].name, "My Subscription");
        assert!(subs[0].is_default);
        assert_eq!(subs[1].id, "00000000-0000-0000-0000-000000000002");
        assert!(!subs[1].is_default);
    }

    #[test]
    fn test_parse_cognitive_accounts() {
        let json = r#"[
            {
                "name": "my-openai",
                "location": "eastus",
                "kind": "OpenAI",
                "resourceGroup": "my-rg",
                "properties": {
                    "endpoint": "https://my-openai.openai.azure.com/"
                }
            }
        ]"#;

        let accounts: Vec<AzCognitiveAccount> = serde_json::from_str(json).unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].name, "my-openai");
        assert_eq!(accounts[0].resource_group.as_deref(), Some("my-rg"));
        assert_eq!(
            accounts[0].endpoint(),
            Some("https://my-openai.openai.azure.com/")
        );
    }

    #[test]
    fn test_parse_deployments() {
        let json = r#"[
            {
                "name": "gpt-5.4-mini",
                "properties": {
                    "model": {
                        "name": "gpt-5.4-mini",
                        "version": "2024-11-20"
                    }
                }
            },
            {
                "name": "text-embedding",
                "properties": {
                    "model": {
                        "name": "text-embedding-ada-002",
                        "version": "2"
                    }
                }
            }
        ]"#;

        let deployments: Vec<AzDeployment> = serde_json::from_str(json).unwrap();
        assert_eq!(deployments.len(), 2);
        assert_eq!(deployments[0].name, "gpt-5.4-mini");
        assert_eq!(
            deployments[0]
                .properties
                .as_ref()
                .unwrap()
                .model
                .as_ref()
                .unwrap()
                .name
                .as_deref(),
            Some("gpt-5.4-mini")
        );
    }

    #[test]
    fn test_subscription_display() {
        let sub = AzSubscription {
            id: "abc".to_string(),
            name: "My Sub".to_string(),
            is_default: true,
        };
        assert_eq!(format!("{sub}"), "My Sub (default)");

        let sub2 = AzSubscription {
            id: "def".to_string(),
            name: "Other".to_string(),
            is_default: false,
        };
        assert_eq!(format!("{sub2}"), "Other");
    }

    #[test]
    fn test_deployment_display() {
        let dep = AzDeployment {
            name: "gpt-5.4-mini".to_string(),
            properties: Some(AzDeploymentProperties {
                model: Some(AzDeploymentModel {
                    name: Some("gpt-5.4-mini".to_string()),
                    version: Some("2024-11-20".to_string()),
                }),
            }),
        };
        assert_eq!(format!("{dep}"), "gpt-5.4-mini [gpt-5.4-mini]");
    }

    #[test]
    fn test_deployment_display_no_model() {
        let dep = AzDeployment {
            name: "my-deploy".to_string(),
            properties: None,
        };
        assert_eq!(format!("{dep}"), "my-deploy [unknown model]");
    }

    #[test]
    fn test_parse_foundry_accounts() {
        let json = r#"[
            {
                "name": "my-foundry",
                "location": "swedencentral",
                "kind": "AIServices",
                "resourceGroup": "my-rg",
                "properties": {
                    "endpoint": "https://my-foundry.services.ai.azure.com/"
                }
            }
        ]"#;

        let accounts: Vec<AzCognitiveAccount> = serde_json::from_str(json).unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].name, "my-foundry");
        assert_eq!(accounts[0].kind, "AIServices");
        assert_eq!(accounts[0].resource_group.as_deref(), Some("my-rg"));
        assert_eq!(
            accounts[0].endpoint(),
            Some("https://my-foundry.services.ai.azure.com/")
        );
    }

    #[test]
    fn test_cognitive_account_no_endpoint() {
        let acc = AzCognitiveAccount {
            name: "test".to_string(),
            location: "westus".to_string(),
            kind: "OpenAI".to_string(),
            properties: None,
            resource_group: None,
        };
        assert_eq!(acc.endpoint(), None);
    }

    // --- Task 1.7: capabilities_for_deployment ---

    #[test]
    fn test_capabilities_for_image_models() {
        assert_eq!(
            capabilities_for_deployment("gpt-image-2"),
            vec![crate::config::Capability::Image]
        );
        assert_eq!(
            capabilities_for_deployment("dall-e-3"),
            vec![crate::config::Capability::Image]
        );
        assert_eq!(
            capabilities_for_deployment("GPT-Image-1"),
            vec![crate::config::Capability::Image],
            "matching should be case-insensitive"
        );
    }

    #[test]
    fn test_capabilities_for_video_models() {
        assert_eq!(
            capabilities_for_deployment("sora-2"),
            vec![crate::config::Capability::Video]
        );
    }

    #[test]
    fn test_capabilities_for_embedding_models() {
        assert_eq!(
            capabilities_for_deployment("text-embedding-3-large"),
            vec![crate::config::Capability::Embedding]
        );
        assert_eq!(
            capabilities_for_deployment("my-embedding-deployment"),
            vec![crate::config::Capability::Embedding]
        );
    }

    #[test]
    fn test_capabilities_default_to_chat() {
        assert_eq!(
            capabilities_for_deployment("gpt-5.4"),
            vec![crate::config::Capability::Chat]
        );
        assert_eq!(
            capabilities_for_deployment("claude-sonnet-5"),
            vec![crate::config::Capability::Chat]
        );
    }

    fn resource() -> AzCognitiveAccount {
        serde_json::from_str(
            r#"{"name": "res", "kind": "AIServices", "location": "swedencentral",
                "resourceGroup": "rg",
                "properties": {"endpoint": "https://res.cognitiveservices.azure.com/"}}"#,
        )
        .unwrap()
    }

    fn deployment(name: &str, model: &str) -> AzDeployment {
        serde_json::from_value(serde_json::json!({
            "name": name, "properties": {"model": {"name": model}}
        }))
        .unwrap()
    }

    #[test]
    fn foundry_node_uses_the_deployment_name_and_the_foundry_host() {
        let (id, node) = node_for_deployment(
            &ProviderKind::MicrosoftFoundry,
            &resource(),
            &deployment("my-terra", "gpt-6.1-terra"),
        )
        .unwrap();
        assert_eq!(id, "microsoft-foundry/my-terra");
        assert_eq!(node.model.as_deref(), Some("my-terra"));
        assert_eq!(
            node.endpoint.as_deref(),
            Some("https://res.services.ai.azure.com")
        );
        assert_eq!(node.auth, Some(Auth::AzureCli(true)));
        assert_eq!(node.capabilities, [Capability::Chat]);
    }

    #[test]
    fn azure_openai_node_gets_its_capabilities_from_the_model() {
        let (id, node) = node_for_deployment(
            &ProviderKind::AzureOpenAi,
            &resource(),
            &deployment("pictures", "gpt-image-2"),
        )
        .unwrap();
        assert_eq!(id, "azure-openai/pictures");
        assert_eq!(node.deployment.as_deref(), Some("pictures"));
        assert_eq!(node.capabilities, [Capability::Image]);
    }

    #[test]
    fn microsoft_models_get_their_capability() {
        assert_eq!(
            capabilities_for_deployment("MAI-Image-2.6-Flash"),
            [Capability::Image]
        );
        assert_eq!(
            capabilities_for_deployment("Microsoft-Decision-1"),
            [Capability::Eval]
        );
    }

    #[test]
    fn the_subscription_is_passed_per_call() {
        let args = scoped(&["cognitiveservices", "account", "list"], Some("sub-1"));
        assert_eq!(args[3..], ["--subscription", "sub-1", "-o", "json"]);
        let args = scoped(&["cognitiveservices", "account", "list"], None);
        assert_eq!(args[3..], ["-o", "json"]);
    }
}
