//! What a node of each provider looks like: which fields it takes, how it can authenticate,
//! and how the answers become an [`AiNode`] with its id.
//!
//! The single source for flags, prompts and validation in the configuration commands.

use std::fmt;
use std::str::FromStr;

use anyhow::{Result, bail};

use crate::azure_discover::capabilities_for_deployment;
use crate::config::{AiNode, Auth, Capability, ProviderKind};
use crate::local_agent::agent_name;

/// The configurable providers, in the order they are offered.
pub(crate) const PROVIDER_ORDER: [ProviderKind; 8] = [
    ProviderKind::OpenAi,
    ProviderKind::Anthropic,
    ProviderKind::AzureOpenAi,
    ProviderKind::MicrosoftFoundry,
    ProviderKind::VertexAi,
    ProviderKind::Ollama,
    ProviderKind::LocalAgent,
    ProviderKind::TypeSafe,
];

/// The endpoint Ollama listens on by default. Never stored in a node.
const OLLAMA_DEFAULT_ENDPOINT: &str = "http://localhost:11434";

/// The local agents ailloy can drive.
pub(crate) const LOCAL_AGENT_BINARIES: [&str; 3] = ["claude", "codex", "copilot"];

/// How a node authenticates, as picked by a human. Becomes an [`Auth`] in the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuthChoice {
    /// Read the API key from the provider's usual environment variable.
    Env,
    /// Store the API key in the config file.
    ApiKey,
    /// Store the API key in the OS keychain.
    Keychain,
    /// Use the Azure CLI's login (`az login`).
    AzureCli,
    /// Use the Google Cloud CLI's login (`gcloud auth login`).
    GcloudCli,
    /// Use the managed identity of the Azure resource the process runs on.
    ManagedIdentity,
}

impl AuthChoice {
    /// Every choice, for building argument parsers and menus.
    pub const ALL: &'static [AuthChoice] = &[
        AuthChoice::Env,
        AuthChoice::ApiKey,
        AuthChoice::Keychain,
        AuthChoice::AzureCli,
        AuthChoice::GcloudCli,
        AuthChoice::ManagedIdentity,
    ];

    /// The name used on the command line, for example `azure-cli`.
    pub fn name(self) -> &'static str {
        match self {
            AuthChoice::Env => "env",
            AuthChoice::ApiKey => "api-key",
            AuthChoice::Keychain => "keychain",
            AuthChoice::AzureCli => "azure-cli",
            AuthChoice::GcloudCli => "gcloud-cli",
            AuthChoice::ManagedIdentity => "managed-identity",
        }
    }

    /// Whether the choice needs an API key from the user.
    pub(crate) fn needs_key(self) -> bool {
        matches!(self, AuthChoice::ApiKey | AuthChoice::Keychain)
    }

    /// The choice as a menu line, saying what it means for `provider`.
    pub(crate) fn describe(self, provider: &ProviderKind) -> String {
        let meaning = match self {
            AuthChoice::Env => format!("read the API key from ${}", env_var_for(provider)),
            AuthChoice::ApiKey => "store the API key in the config file".to_string(),
            AuthChoice::Keychain => "store the API key in the OS keychain".to_string(),
            AuthChoice::AzureCli => "use your az login".to_string(),
            AuthChoice::GcloudCli => "use your gcloud login".to_string(),
            AuthChoice::ManagedIdentity => "when running on an Azure resource".to_string(),
        };
        format!("{self} ({meaning})")
    }

    pub(crate) fn of(auth: &Auth) -> Self {
        match auth {
            Auth::Env(_) => AuthChoice::Env,
            Auth::ApiKey(_) => AuthChoice::ApiKey,
            Auth::Keychain(_) => AuthChoice::Keychain,
            Auth::AzureCli(_) => AuthChoice::AzureCli,
            Auth::GcloudCli(_) => AuthChoice::GcloudCli,
            Auth::ManagedIdentity(_) => AuthChoice::ManagedIdentity,
        }
    }
}

impl fmt::Display for AuthChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for AuthChoice {
    type Err = String;

    /// Accepts the command-line spelling (`api-key`) and the config file's (`api_key`).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let name = s.replace('_', "-");
        Self::ALL
            .iter()
            .copied()
            .find(|c| c.name() == name)
            .ok_or_else(|| format!("unknown auth method '{s}'. Valid: {}", join(Self::ALL)))
    }
}

/// A provider-specific connection field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Model,
    Endpoint,
    Deployment,
    ApiVersion,
    Binary,
    Project,
    Location,
}

impl Field {
    const ALL: [Field; 7] = [
        Field::Model,
        Field::Endpoint,
        Field::Deployment,
        Field::ApiVersion,
        Field::Binary,
        Field::Project,
        Field::Location,
    ];

    pub(crate) fn flag(self) -> &'static str {
        match self {
            Field::Model => "--model",
            Field::Endpoint => "--endpoint",
            Field::Deployment => "--deployment",
            Field::ApiVersion => "--api-version",
            Field::Binary => "--binary",
            Field::Project => "--project",
            Field::Location => "--location",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Field::Model => "Model",
            Field::Endpoint => "Endpoint",
            Field::Deployment => "Deployment",
            Field::ApiVersion => "API version",
            Field::Binary => "Agent",
            Field::Project => "Google Cloud project",
            Field::Location => "Location",
        }
    }
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.flag())
    }
}

/// How one provider uses a [`Field`].
pub(crate) struct FieldRule {
    pub(crate) field: Field,
    pub(crate) required: bool,
    /// Used when nothing is given.
    pub(crate) default: Option<&'static str>,
    /// Shown next to the label, usually an example.
    pub(crate) hint: Option<&'static str>,
}

/// The fields a provider takes, in the order they are asked for.
pub(crate) fn field_rules(provider: &ProviderKind) -> Vec<FieldRule> {
    let required = |field, hint| FieldRule {
        field,
        required: true,
        default: None,
        hint,
    };
    let optional = |field, hint| FieldRule {
        field,
        required: false,
        default: None,
        hint,
    };
    const API_VERSION_HINT: Option<&str> = Some("blank for the current v1 API");
    match provider {
        ProviderKind::OpenAi => vec![
            required(Field::Model, None),
            optional(Field::Endpoint, Some("blank for api.openai.com")),
        ],
        ProviderKind::Anthropic => vec![required(Field::Model, None)],
        ProviderKind::TypeSafe => vec![
            FieldRule {
                default: Some(crate::typesafe::DEFAULT_MODEL),
                ..required(Field::Model, None)
            },
            optional(Field::Endpoint, Some("blank for api.typesafe.ai")),
        ],
        ProviderKind::AzureOpenAi => vec![
            required(
                Field::Endpoint,
                Some("like https://my-instance.openai.azure.com"),
            ),
            required(Field::Deployment, None),
            optional(Field::ApiVersion, API_VERSION_HINT),
        ],
        ProviderKind::MicrosoftFoundry => vec![
            required(
                Field::Endpoint,
                Some("like https://my-instance.services.ai.azure.com"),
            ),
            required(Field::Model, Some("the deployment's name")),
            optional(Field::ApiVersion, API_VERSION_HINT),
        ],
        ProviderKind::VertexAi => vec![
            required(Field::Project, None),
            FieldRule {
                default: Some("us-central1"),
                ..required(Field::Location, None)
            },
            required(Field::Model, None),
        ],
        ProviderKind::Ollama => vec![
            FieldRule {
                default: Some(OLLAMA_DEFAULT_ENDPOINT),
                ..optional(Field::Endpoint, None)
            },
            required(Field::Model, None),
        ],
        ProviderKind::LocalAgent => vec![required(Field::Binary, None)],
    }
}

/// The ways a provider can authenticate, the recommended one first. Empty when it needs none.
pub(crate) fn auth_choices(provider: &ProviderKind) -> &'static [AuthChoice] {
    match provider {
        ProviderKind::OpenAi | ProviderKind::Anthropic | ProviderKind::TypeSafe => {
            &[AuthChoice::Env, AuthChoice::Keychain, AuthChoice::ApiKey]
        }
        ProviderKind::AzureOpenAi | ProviderKind::MicrosoftFoundry => &[
            AuthChoice::AzureCli,
            AuthChoice::Keychain,
            AuthChoice::ApiKey,
            AuthChoice::ManagedIdentity,
        ],
        ProviderKind::VertexAi => &[AuthChoice::GcloudCli],
        ProviderKind::Ollama | ProviderKind::LocalAgent => &[],
    }
}

/// The conventional environment variable holding a provider's API key.
fn env_var_for(provider: &ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Anthropic => "ANTHROPIC_API_KEY",
        ProviderKind::TypeSafe => "TYPESAFE_API_KEY",
        _ => "OPENAI_API_KEY",
    }
}

/// The answers describing a node, before they are checked and become one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NodeDraft {
    pub(crate) provider: ProviderKind,
    pub(crate) model: Option<String>,
    pub(crate) endpoint: Option<String>,
    pub(crate) deployment: Option<String>,
    pub(crate) api_version: Option<String>,
    pub(crate) binary: Option<String>,
    pub(crate) project: Option<String>,
    pub(crate) location: Option<String>,
    /// `None` means the provider's recommended choice (or, when editing, no change).
    pub(crate) auth: Option<AuthChoice>,
    pub(crate) key: Option<String>,
    pub(crate) alias: Option<String>,
    /// Empty means the usual ones for the provider and model.
    pub(crate) capabilities: Vec<Capability>,
}

impl NodeDraft {
    pub(crate) fn new(provider: ProviderKind) -> Self {
        NodeDraft {
            provider,
            model: None,
            endpoint: None,
            deployment: None,
            api_version: None,
            binary: None,
            project: None,
            location: None,
            auth: None,
            key: None,
            alias: None,
            capabilities: Vec::new(),
        }
    }

    /// The draft that describes `node` as it is. Fields the provider does not use are left out.
    pub(crate) fn from_node(node: &AiNode) -> Self {
        let mut draft = NodeDraft {
            alias: node.alias.clone(),
            capabilities: node.capabilities.clone(),
            ..Self::new(node.provider.clone())
        };
        for rule in field_rules(&node.provider) {
            let value = match rule.field {
                Field::Model => &node.model,
                Field::Endpoint => &node.endpoint,
                Field::Deployment => &node.deployment,
                Field::ApiVersion => &node.api_version,
                Field::Binary => &node.binary,
                Field::Project => &node.project,
                Field::Location => &node.location,
            };
            draft.set(rule.field, value.clone());
        }
        draft
    }

    fn slot(&mut self, field: Field) -> &mut Option<String> {
        match field {
            Field::Model => &mut self.model,
            Field::Endpoint => &mut self.endpoint,
            Field::Deployment => &mut self.deployment,
            Field::ApiVersion => &mut self.api_version,
            Field::Binary => &mut self.binary,
            Field::Project => &mut self.project,
            Field::Location => &mut self.location,
        }
    }

    pub(crate) fn set(&mut self, field: Field, value: Option<String>) {
        *self.slot(field) = value;
    }

    /// The trimmed value of a field, `None` when blank.
    pub(crate) fn get(&self, field: Field) -> Option<&str> {
        let value = match field {
            Field::Model => &self.model,
            Field::Endpoint => &self.endpoint,
            Field::Deployment => &self.deployment,
            Field::ApiVersion => &self.api_version,
            Field::Binary => &self.binary,
            Field::Project => &self.project,
            Field::Location => &self.location,
        };
        value.as_deref().map(str::trim).filter(|v| !v.is_empty())
    }

    /// Required fields that have neither a value nor a default.
    pub(crate) fn missing(&self) -> Vec<Field> {
        field_rules(&self.provider)
            .iter()
            .filter(|r| r.required && r.default.is_none() && self.get(r.field).is_none())
            .map(|r| r.field)
            .collect()
    }

    /// The capabilities a node like this usually has, going by its model name.
    pub(crate) fn usual_capabilities(&self) -> Vec<Capability> {
        if self.provider == ProviderKind::TypeSafe {
            return vec![Capability::Eval];
        }
        let name = self
            .get(Field::Deployment)
            .or_else(|| self.get(Field::Model))
            .unwrap_or_default();
        let guess = capabilities_for_deployment(name);
        if guess.iter().all(|c| self.provider.supports_capability(c)) {
            guess
        } else {
            vec![Capability::Chat]
        }
    }

    /// Fail when a value was given for a field the provider does not use.
    pub(crate) fn check_applicable(&self) -> Result<()> {
        let rules = field_rules(&self.provider);
        let extra: Vec<Field> = Field::ALL
            .into_iter()
            .filter(|f| self.get(*f).is_some() && !rules.iter().any(|r| r.field == *f))
            .collect();
        if !extra.is_empty() {
            let takes: Vec<Field> = rules.iter().map(|r| r.field).collect();
            bail!(
                "{} does not apply to {} nodes (they take: {})",
                join(&extra),
                self.provider,
                join(&takes)
            );
        }
        let choices = auth_choices(&self.provider);
        if let Some(auth) = self.auth
            && !choices.contains(&auth)
        {
            if choices.is_empty() {
                bail!(
                    "{} nodes need no authentication, drop --auth",
                    self.provider
                );
            }
            bail!(
                "--auth {auth} does not work for {} nodes. Valid: {}",
                self.provider,
                join(choices)
            );
        }
        Ok(())
    }

    /// Build a new node and its id, `{provider}/{model|deployment|binary}`.
    pub(crate) fn build(&self) -> Result<(String, AiNode)> {
        let mut draft = self.clone();
        draft.auth = self
            .auth
            .or_else(|| auth_choices(&self.provider).first().copied());
        draft.build_onto(&AiNode::new(self.provider.clone()))
    }

    /// Apply the draft to an existing node, keeping everything the draft does not describe:
    /// its default parameters, and its auth unless the draft changes it.
    pub(crate) fn build_onto(&self, base: &AiNode) -> Result<(String, AiNode)> {
        self.check_applicable()?;
        let missing = self.missing();
        if !missing.is_empty() {
            bail!("{} nodes need {}", self.provider, join(&missing));
        }

        let mut node = base.clone();
        let current = base.auth.as_ref().map(AuthChoice::of);
        if self.key.is_some() && self.auth.or(current).is_none() {
            if auth_choices(&self.provider).is_empty() {
                bail!("{} nodes need no API key, leave it out", self.provider);
            }
            bail!("say what to do with the API key: --auth keychain or --auth api-key");
        }
        if let Some(choice) = self.auth.or(current)
            && (self.key.is_some() || Some(choice) != current)
        {
            node.auth = Some(self.resolve_auth(choice)?);
        }

        let alias = self.alias.as_deref().map(str::trim);
        node.alias = alias.filter(|a| !a.is_empty()).map(str::to_string);

        if self.capabilities.is_empty() {
            node.capabilities = self.usual_capabilities();
        } else {
            // A capability the node already has is not questioned, so an old node stays editable.
            if let Some(cap) = self
                .capabilities
                .iter()
                .find(|c| !self.provider.supports_capability(c) && !base.capabilities.contains(c))
            {
                bail!(
                    "{} nodes cannot do '{cap}'. Valid: {}",
                    self.provider,
                    join(&self.provider.supported_capabilities())
                );
            }
            node.capabilities = self.capabilities.clone();
        }

        for rule in field_rules(&self.provider) {
            let value = self.get(rule.field).or(rule.default).map(str::to_string);
            match rule.field {
                Field::Model => node.model = value,
                Field::Endpoint => {
                    node.endpoint = value.filter(|e| !self.is_default_endpoint(e));
                }
                Field::Deployment => node.deployment = value,
                Field::ApiVersion => node.api_version = value,
                Field::Binary => node.binary = value,
                Field::Project => node.project = value,
                Field::Location => node.location = value,
            }
        }
        if let Some(binary) = node.binary.as_deref()
            && self.provider == ProviderKind::LocalAgent
            // One the node already has is not questioned.
            && base.binary.as_deref() != Some(binary)
            && !LOCAL_AGENT_BINARIES.contains(&agent_name(binary).as_str())
        {
            bail!(
                "unknown agent '{binary}'. Valid: {}, also with a path",
                join(&LOCAL_AGENT_BINARIES)
            );
        }
        Ok((node_id(&node), node))
    }

    fn is_default_endpoint(&self, endpoint: &str) -> bool {
        let default = match self.provider {
            ProviderKind::Ollama => OLLAMA_DEFAULT_ENDPOINT,
            ProviderKind::TypeSafe => crate::typesafe::DEFAULT_ENDPOINT,
            _ => return false,
        };
        endpoint.trim_end_matches('/') == default
    }

    fn resolve_auth(&self, choice: AuthChoice) -> Result<Auth> {
        let key = self.key.as_deref().map(str::trim).filter(|k| !k.is_empty());
        if key.is_some() && !choice.needs_key() {
            bail!(
                "an API key was given, but {choice} auth does not use one; \
                 choose --auth keychain or --auth api-key"
            );
        }
        Ok(match choice {
            AuthChoice::Env => Auth::Env(env_var_for(&self.provider).to_string()),
            AuthChoice::ApiKey => match key {
                Some(key) => Auth::ApiKey(key.to_string()),
                None => bail!(
                    "API key needed for api-key auth: pass --key-stdin and pipe the key in, \
                     or choose another --auth"
                ),
            },
            AuthChoice::Keychain => Auth::Keychain(true),
            AuthChoice::AzureCli => Auth::AzureCli(true),
            AuthChoice::GcloudCli => Auth::GcloudCli(true),
            AuthChoice::ManagedIdentity => Auth::ManagedIdentity(true),
        })
    }
}

/// The id a node gets from its provider and model, deployment or binary.
pub(crate) fn node_id(node: &AiNode) -> String {
    let name = match node.provider {
        ProviderKind::AzureOpenAi => node.deployment.clone(),
        ProviderKind::LocalAgent => node.binary.as_deref().map(agent_name),
        _ => node.model.clone(),
    };
    format!("{}/{}", node.provider, name.unwrap_or_default())
}

/// Comma-separated list for messages.
pub(crate) fn join<T: fmt::Display>(items: &[T]) -> String {
    let items: Vec<String> = items.iter().map(T::to_string).collect();
    items.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(provider: ProviderKind, fields: &[(Field, &str)]) -> NodeDraft {
        let mut draft = NodeDraft::new(provider);
        for (field, value) in fields {
            draft.set(*field, Some(value.to_string()));
        }
        draft
    }

    fn openai() -> NodeDraft {
        draft(ProviderKind::OpenAi, &[(Field::Model, "gpt-5.4-mini")])
    }

    fn azure() -> NodeDraft {
        draft(
            ProviderKind::AzureOpenAi,
            &[
                (Field::Endpoint, "https://x.openai.azure.com"),
                (Field::Deployment, "gpt-4o"),
            ],
        )
    }

    fn error(draft: &NodeDraft) -> String {
        draft.build().unwrap_err().to_string()
    }

    #[test]
    fn openai_defaults_to_env_auth_and_chat() {
        let (id, node) = openai().build().unwrap();
        assert_eq!(id, "openai/gpt-5.4-mini");
        assert_eq!(node.provider, ProviderKind::OpenAi);
        assert_eq!(node.model.as_deref(), Some("gpt-5.4-mini"));
        assert_eq!(node.auth, Some(Auth::Env("OPENAI_API_KEY".into())));
        assert_eq!(node.capabilities, vec![Capability::Chat]);
    }

    #[test]
    fn api_key_auth_requires_a_key() {
        let mut d = openai();
        d.auth = Some(AuthChoice::ApiKey);
        assert!(error(&d).contains("API key"));
        d.key = Some("sk-123".into());
        let (_, node) = d.build().unwrap();
        assert_eq!(node.auth, Some(Auth::ApiKey("sk-123".into())));
    }

    #[test]
    fn keychain_auth_never_puts_the_key_in_the_node() {
        let mut d = openai();
        d.auth = Some(AuthChoice::Keychain);
        d.key = Some("sk-123".into());
        let (_, node) = d.build().unwrap();
        assert_eq!(node.auth, Some(Auth::Keychain(true)));
    }

    #[test]
    fn anthropic_uses_its_own_env_var() {
        let (id, node) = draft(
            ProviderKind::Anthropic,
            &[(Field::Model, "claude-sonnet-5")],
        )
        .build()
        .unwrap();
        assert_eq!(id, "anthropic/claude-sonnet-5");
        assert_eq!(node.auth, Some(Auth::Env("ANTHROPIC_API_KEY".into())));
    }

    #[test]
    fn azure_openai_id_is_the_deployment_and_blank_api_version_is_none() {
        let mut d = azure();
        d.api_version = Some("  ".into());
        let (id, node) = d.build().unwrap();
        assert_eq!(id, "azure-openai/gpt-4o");
        assert_eq!(node.deployment.as_deref(), Some("gpt-4o"));
        assert!(node.api_version.is_none());
        assert_eq!(node.auth, Some(Auth::AzureCli(true)));
    }

    #[test]
    fn missing_lists_every_required_field() {
        let d = NodeDraft::new(ProviderKind::AzureOpenAi);
        assert_eq!(d.missing(), [Field::Endpoint, Field::Deployment]);
        let err = error(&d);
        assert!(err.contains("--endpoint"), "{err}");
        assert!(err.contains("--deployment"), "{err}");
    }

    #[test]
    fn foundry_id_is_the_model() {
        let (id, node) = draft(
            ProviderKind::MicrosoftFoundry,
            &[
                (Field::Endpoint, "https://x.services.ai.azure.com"),
                (Field::Model, "gpt-4o"),
            ],
        )
        .build()
        .unwrap();
        assert_eq!(id, "microsoft-foundry/gpt-4o");
        assert_eq!(node.model.as_deref(), Some("gpt-4o"));
    }

    #[test]
    fn vertex_defaults_the_location_and_uses_gcloud() {
        let (id, node) = draft(
            ProviderKind::VertexAi,
            &[(Field::Project, "my-proj"), (Field::Model, "gemini-3-pro")],
        )
        .build()
        .unwrap();
        assert_eq!(id, "vertex-ai/gemini-3-pro");
        assert_eq!(node.project.as_deref(), Some("my-proj"));
        assert_eq!(node.location.as_deref(), Some("us-central1"));
        assert_eq!(node.auth, Some(Auth::GcloudCli(true)));
    }

    #[test]
    fn ollama_default_endpoint_is_dropped_and_custom_kept() {
        let mut d = draft(ProviderKind::Ollama, &[(Field::Model, "llama3.2")]);
        let (id, node) = d.build().unwrap();
        assert_eq!(id, "ollama/llama3.2");
        assert!(node.endpoint.is_none());
        assert!(node.auth.is_none());
        d.endpoint = Some("http://box:11434".into());
        let (_, node) = d.build().unwrap();
        assert_eq!(node.endpoint.as_deref(), Some("http://box:11434"));
    }

    #[test]
    fn typesafe_needs_nothing_and_drops_the_default_endpoint() {
        let mut d = NodeDraft::new(ProviderKind::TypeSafe);
        d.endpoint = Some("https://api.typesafe.ai/".into());
        let (id, node) = d.build().unwrap();
        assert_eq!(id, "typesafe/jev-latest");
        assert_eq!(node.capabilities, vec![Capability::Eval]);
        assert_eq!(node.auth, Some(Auth::Env("TYPESAFE_API_KEY".into())));
        assert_eq!(node.endpoint, None);
        d.endpoint = Some("https://ts.example.com".into());
        let (_, node) = d.build().unwrap();
        assert_eq!(node.endpoint.as_deref(), Some("https://ts.example.com"));
    }

    #[test]
    fn local_agent_takes_only_known_binaries() {
        let (id, node) = draft(ProviderKind::LocalAgent, &[(Field::Binary, "codex")])
            .build()
            .unwrap();
        assert_eq!(id, "local-agent/codex");
        assert_eq!(node.binary.as_deref(), Some("codex"));
        assert!(node.auth.is_none());
        let err = error(&draft(ProviderKind::LocalAgent, &[(Field::Binary, "rm")]));
        assert!(err.contains("claude, codex, copilot"), "{err}");
    }

    #[test]
    fn inapplicable_flag_is_an_error() {
        let mut d = openai();
        d.deployment = Some("d".into());
        let err = error(&d);
        assert!(err.contains("--deployment"), "{err}");
        assert!(err.contains("openai"), "{err}");
        assert!(err.contains("--model, --endpoint"), "{err}");
    }

    #[test]
    fn auth_that_does_not_fit_the_provider_is_an_error() {
        let mut d = openai();
        d.auth = Some(AuthChoice::AzureCli);
        let err = error(&d);
        assert!(err.contains("azure-cli"), "{err}");
        assert!(err.contains("env, keychain, api-key"), "{err}");
        let mut d = draft(ProviderKind::Ollama, &[(Field::Model, "llama3.2")]);
        d.auth = Some(AuthChoice::Env);
        assert!(error(&d).contains("no authentication"));
    }

    #[test]
    fn a_key_without_a_key_auth_is_an_error() {
        let mut d = azure();
        d.key = Some("sk-123".into());
        let err = error(&d);
        assert!(err.contains("--auth keychain"), "{err}");
    }

    #[test]
    fn managed_identity_is_offered_for_azure_and_foundry_only() {
        for provider in PROVIDER_ORDER {
            let azure = matches!(
                provider,
                ProviderKind::AzureOpenAi | ProviderKind::MicrosoftFoundry
            );
            assert_eq!(
                auth_choices(&provider).contains(&AuthChoice::ManagedIdentity),
                azure,
                "{provider}"
            );
        }
        let mut d = azure();
        d.auth = Some(AuthChoice::ManagedIdentity);
        assert_eq!(d.build().unwrap().1.auth, Some(Auth::ManagedIdentity(true)));
    }

    #[test]
    fn auth_choice_parses_both_spellings() {
        assert_eq!("api-key".parse(), Ok(AuthChoice::ApiKey));
        assert_eq!("api_key".parse(), Ok(AuthChoice::ApiKey));
        for &choice in AuthChoice::ALL {
            assert_eq!(choice.to_string().parse(), Ok(choice));
        }
        let err = "nope".parse::<AuthChoice>().unwrap_err();
        assert!(err.contains("managed-identity"), "{err}");
    }

    #[test]
    fn unsupported_capability_is_an_error() {
        let mut d = draft(ProviderKind::Anthropic, &[(Field::Model, "claude-x")]);
        d.capabilities = vec![Capability::Image];
        let err = error(&d);
        assert!(err.contains("image"), "{err}");
        assert!(err.contains("anthropic"), "{err}");
    }

    #[test]
    fn capabilities_default_from_the_model_name() {
        let mut d = openai();
        d.model = Some("gpt-image-2".into());
        assert_eq!(d.build().unwrap().1.capabilities, vec![Capability::Image]);
        let mut d = azure();
        d.deployment = Some("text-embedding-3-large".into());
        assert_eq!(
            d.build().unwrap().1.capabilities,
            vec![Capability::Embedding]
        );
    }

    #[test]
    fn an_existing_node_round_trips() {
        let mut node = AiNode::new(ProviderKind::AzureOpenAi);
        node.endpoint = Some("https://x.openai.azure.com".into());
        node.deployment = Some("gpt-4o".into());
        node.api_version = Some("2025-04-01-preview".into());
        node.auth = Some(Auth::ApiKey("sk-xyz".into()));
        node.alias = Some("azure-fast".into());
        node.capabilities = vec![Capability::Chat, Capability::Embedding];
        node.node_defaults = Some([("image.quality".to_string(), "high".to_string())].into());
        let (id, rebuilt) = NodeDraft::from_node(&node).build_onto(&node).unwrap();
        assert_eq!(id, "azure-openai/gpt-4o");
        assert_eq!(rebuilt, node);
    }

    #[test]
    fn editing_keeps_a_custom_env_var_and_absent_auth() {
        let mut node = openai().build().unwrap().1;
        node.auth = Some(Auth::Env("MY_OPENAI_KEY".into()));
        let mut d = NodeDraft::from_node(&node);
        d.model = Some("gpt-x".into());
        let (id, rebuilt) = d.build_onto(&node).unwrap();
        assert_eq!(id, "openai/gpt-x");
        assert_eq!(rebuilt.auth, Some(Auth::Env("MY_OPENAI_KEY".into())));
        node.auth = None;
        let (_, rebuilt) = NodeDraft::from_node(&node).build_onto(&node).unwrap();
        assert_eq!(rebuilt.auth, None);
    }
}
