//! `clone-template` archive source.
//!
//! Mirrors `app.setup.templates/get-template-stream`: a local
//! `builtin-templates/<id>` file wins, otherwise the `:file-uri` of the
//! embedded onboarding entry is downloaded and must answer 200. The URIs are
//! fixed constants from `onboarding.edn`, not caller input, so the transport
//! uses the unrestricted policy.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use httpclient::{BinaryTransport, FetchRequest, ReqwestTransport, SsrfPolicy};
use rpc::commands::clone_template::TemplateSource;
use rpc::commands::templates::Template;

const TEMPLATE_TIMEOUT: Duration = Duration::from_secs(30);
const TEMPLATE_MAX_REDIRECTS: usize = 3;

/// Local directory first, embedded `:file-uri` second.
pub struct BuiltinTemplateSource {
    templates: Vec<Template>,
    directory: PathBuf,
    transport: ReqwestTransport,
    max_body: usize,
}

impl BuiltinTemplateSource {
    #[must_use]
    pub fn new(templates: Vec<Template>, max_body: usize) -> Self {
        let directory = std::env::current_dir().map_or_else(
            |_| PathBuf::from("builtin-templates"),
            |cwd| cwd.join("builtin-templates"),
        );
        Self {
            templates,
            directory,
            transport: ReqwestTransport::new(SsrfPolicy::unrestricted()),
            max_body,
        }
    }
}

#[async_trait]
impl TemplateSource for BuiltinTemplateSource {
    async fn template(&self, template_id: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(template) = self.templates.iter().find(|row| row.id == template_id) else {
            return Ok(None);
        };

        let path = self.directory.join(template_id);
        match tokio::fs::read(&path).await {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!("unable to read {}: {error}", path.display()));
            }
        }

        let response = self
            .transport
            .fetch(FetchRequest {
                uri: template.file_uri.clone(),
                timeout: TEMPLATE_TIMEOUT,
                max_redirects: TEMPLATE_MAX_REDIRECTS,
                max_body: self.max_body,
            })
            .await
            .map_err(|error| format!("unable to download {}: {error}", template.file_uri))?;
        if response.status != 200 {
            return Err(format!(
                "unable to download {}, received status {}",
                template.file_uri, response.status
            ));
        }
        if response.truncated {
            return Err(format!(
                "template {} is larger than the {} byte limit",
                template.file_uri, self.max_body
            ));
        }
        Ok(Some(response.body))
    }
}
