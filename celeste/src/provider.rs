use std::io::{self, BufRead, IsTerminal};

use celeste_client::{Client, ProviderId, ProviderRegistration};
use celeste_providers::ProviderAuth;
use clap::{Args, Subcommand};

#[derive(Subcommand)]
pub enum Action {
    #[command(about = "Fetch models.dev models and save a credential in the OS keychain")]
    Add(Add),
    #[command(about = "List registered providers and their model counts")]
    List,
    #[command(about = "List the available model IDs")]
    Models {
        provider: Option<String>,
        /// Include completion-only, deprecated and unknown models.
        #[arg(long)]
        all: bool,
        /// Include effective capabilities and limits.
        #[arg(long)]
        details: bool,
    },
}

#[derive(Args)]
pub struct Add {
    #[arg(help = format!("Supported providers: {}", ProviderId::ALL.map(ProviderId::id).join(", ")), value_parser = parse_id)]
    provider: ProviderId,
    #[arg(
        long,
        help = "Read one key from piped standard input",
        conflicts_with = "catalog_only"
    )]
    key_stdin: bool,
    #[arg(long, help = "Fetch models without supplying a credential")]
    catalog_only: bool,
}

fn parse_id(value: &str) -> Result<ProviderId, String> {
    value.trim().to_ascii_lowercase().parse().map_err(|_| {
        format!(
            "choose one of: {}",
            ProviderId::ALL.map(ProviderId::id).join(", ")
        )
    })
}

impl Add {
    async fn registration(self) -> Result<ProviderRegistration, Box<dyn std::error::Error>> {
        let mut registration = ProviderRegistration {
            id: self.provider,
            api_key: None,
        };
        match self.provider.auth() {
            ProviderAuth::CodexOAuth => {
                if self.key_stdin {
                    return Err("codex uses browser sign-in; omit --key-stdin".into());
                }
                if !self.catalog_only {
                    registration.api_key = Some(celeste_server::codex::authorize().await?);
                }
            }
            ProviderAuth::GrokOAuth => {
                if self.key_stdin {
                    return Err("grok uses device sign-in; omit --key-stdin".into());
                }
                if !self.catalog_only {
                    registration.api_key = Some(
                        celeste_server::grok::authorize(|url, code| {
                            println!(
                                "Open this URL in your browser and enter the code:\n\n  {url}\n\n  Code: {code}\n"
                            );
                        })
                        .await?,
                    );
                }
            }
            ProviderAuth::ApiKey if !self.catalog_only => {
                let secret = if self.key_stdin {
                    if io::stdin().is_terminal() {
                        return Err("--key-stdin requires a pipe; omit it for a hidden prompt".into());
                    }
                    let mut line = String::new();
                    io::stdin().lock().read_line(&mut line)?;
                    line
                } else {
                    rpassword::prompt_password("Provider API key: ")?
                };
                if secret.trim().is_empty() {
                    return Err("empty API key".into());
                }
                registration.api_key = Some(secret.trim().to_owned());
            }
            ProviderAuth::ApiKey => (),
        }
        Ok(registration)
    }
}

impl Action {
    pub async fn run(self, client: Client) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            Self::Add(add) => {
                let provider = client.add_provider(add.registration().await?).await?;
                println!(
                    "{}: {} agent models registered",
                    provider.id,
                    provider.models.len()
                );
            }
            Self::List => {
                let providers = client.providers().await?;
                if providers.is_empty() {
                    println!("No providers yet. Use celeste provider add <provider>.");
                }
                for provider in providers {
                    println!("{}\t{} agent models", provider.id, provider.models.len());
                }
            }
            Self::Models {
                provider,
                all,
                details,
            } => {
                let mut found = false;
                for entry in client.providers().await? {
                    if provider.as_ref().is_some_and(|id| id != &entry.id) {
                        continue;
                    }
                    found = true;
                    let models = if all && !entry.details.is_empty() {
                        entry.details.keys().cloned().collect()
                    } else {
                        entry.models
                    };
                    for model in models {
                        if details && let Some(info) = entry.details.get(&model) {
                            let max = info
                                .max_output
                                .map(|n| format!(" · max output {n}"))
                                .unwrap_or_default();
                            println!("{}\t{model}\t{}{max}", entry.id, info.hint());
                        } else {
                            println!("{}\t{model}", entry.id);
                        }
                    }
                }
                if !found {
                    return Err("no matching provider registered".into());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::ProviderId;
    use crate::Cli;
    use clap::Parser;

    #[test]
    fn provider_auth_flows_are_wired() {
        use celeste_providers::ProviderAuth;
        assert!(matches!(ProviderId::Xai.auth(), ProviderAuth::ApiKey));
        assert!(matches!(ProviderId::Codex.auth(), ProviderAuth::CodexOAuth));
        assert!(matches!(ProviderId::Grok.auth(), ProviderAuth::GrokOAuth));
        assert!(matches!(ProviderId::OpenAi.auth(), ProviderAuth::ApiKey));
    }

    #[tokio::test]
    async fn oauth_providers_reject_piped_keys_and_catalog_only_skips_sign_in() {
        for id in [ProviderId::Grok, ProviderId::Codex] {
            let add = super::Add {
                provider: id,
                key_stdin: true,
                catalog_only: false,
            };
            let error = add.registration().await.err().unwrap();
            assert!(error.to_string().contains("key-stdin"));
        }
        for id in [ProviderId::Grok, ProviderId::Codex, ProviderId::Xai] {
            let add = super::Add {
                provider: id,
                key_stdin: false,
                catalog_only: true,
            };
            let registration = add.registration().await.unwrap();
            assert_eq!(registration.id, id);
            assert!(registration.api_key.is_none());
        }
    }

    #[test]
    fn only_native_providers_can_be_added() {
        for id in super::ProviderId::ALL {
            assert!(Cli::try_parse_from(["celeste", "provider", "add", id.id()]).is_ok());
        }
        for id in ["unknown-provider", "../foo", "anthropic"] {
            assert!(Cli::try_parse_from(["celeste", "provider", "add", id]).is_err());
            assert!(
                Cli::try_parse_from(["celeste", "provider", "add", id, "--catalog-only"]).is_err()
            );
        }
    }

    #[test]
    fn provider_secrets_are_never_command_line_values() {
        for flags in [
            vec!["--key", "value"],
            vec!["--key-stdin", "--catalog-only"],
            vec!["--oauth"],
            vec!["--client-id", "public"],
        ] {
            assert!(
                Cli::try_parse_from(
                    ["celeste", "provider", "add", "openai"]
                        .into_iter()
                        .chain(flags)
                )
                .is_err()
            );
        }
        assert!(Cli::try_parse_from(["celeste", "provider", "add", "openai", "--key-stdin"]).is_ok());
        assert!(Cli::try_parse_from(["celeste", "provider", "add", "codex"]).is_ok());
        assert!(
            Cli::try_parse_from(["celeste", "provider", "add", "codex", "--catalog-only"]).is_ok()
        );
    }
}
