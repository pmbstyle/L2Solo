//! Read the two JS configuration formats. A nonempty [AI] replaces
//! [OpenRouter] in full so a local model never inherits remote credentials.
use super::{BTreeMap, ConfigError, fmt, get_opt, parse_bool};
use hyper::Uri;
use std::net::IpAddr;
const OPEN_ROUTER: &str = "https://openrouter.ai/api/v1/chat/completions";

#[derive(Clone, PartialEq)]
pub struct Settings {
    legacy: bool,
    url: String,
    key: String,
    pub(crate) model: String,
    router_model: Option<String>,
    pub(crate) temperature: Option<f64>,
    pub(crate) reasoning: &'static str,
    pub(crate) limit_field: &'static str,
    pub(crate) strict: bool,
    pub(crate) providers: Vec<String>,
    pub(crate) sort: Option<String>,
    pub(crate) fallback: bool,
    pub(crate) parameters: bool,
    pub(crate) concurrency: u32,
}

impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BotInference")
            .field("concurrency", &self.concurrency)
            .finish_non_exhaustive()
    }
}
impl Settings {
    pub(super) fn apply_env(&mut self, read: impl Fn(&str) -> Option<String>) {
        let env = |name| {
            read(name)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let var = |legacy, local| env(if self.legacy { legacy } else { local });
        if let Some(url) = env("L2NODE_AI_API_URL")
            .or_else(|| self.legacy.then(|| env("OPENROUTER_API_URL")).flatten())
        {
            if url.trim_end_matches('/') != self.url.trim_end_matches('/') {
                self.key.clear();
                self.url = url;
            }
        }
        // Keys supplied for the default service must stay on that service
        // when a local endpoint is selected through the generic override.
        if let Some(key) = if self.legacy
            && !self.open_router()
            && (env("L2NODE_AI_API_URL").is_some() || env("OPENROUTER_API_URL").is_none())
        {
            env("L2NODE_AI_API_KEY")
        } else {
            var("OPENROUTER_API_KEY", "L2NODE_AI_API_KEY")
        } {
            self.key = key;
        }
        if let Some(model) = var("OPENROUTER_MODEL", "L2NODE_AI_MODEL") {
            self.model = model;
        }
        if let Some(model) = var(
            "OPENROUTER_PARTY_ROUTER_MODEL",
            "L2NODE_AI_PARTY_ROUTER_MODEL",
        ) {
            self.router_model = Some(model);
        }
    }
    pub(crate) fn router_model(&self) -> &str {
        self.router_model.as_deref().unwrap_or(&self.model)
    }
    pub(crate) fn open_router(&self) -> bool {
        self.url.trim_end_matches('/') == OPEN_ROUTER
    }
    pub(crate) fn key(&self) -> Option<&str> {
        (!self.key.is_empty()).then_some(&self.key)
    }
    pub(crate) fn endpoint(&self) -> Option<Uri> {
        if self.model.is_empty() || self.open_router() && self.key().is_none() {
            return None;
        }
        let uri: Uri = self.url.parse().ok()?;
        let host = uri.host()?.trim_matches(['[', ']']);
        if uri.authority()?.as_str().contains('@') || self.url.contains('#') {
            return None;
        }
        let private = host.eq_ignore_ascii_case("localhost")
            || host.parse::<IpAddr>().is_ok_and(|ip| match ip {
                IpAddr::V4(ip) => ip.is_private() || ip.is_loopback(),
                IpAddr::V6(ip) => ip.is_unique_local() || ip.is_loopback(),
            });
        match uri.scheme_str()? {
            "https" => Some(uri),
            "http" if private => Some(uri),
            _ => None,
        }
    }
}

pub(crate) fn settings(
    ini: &BTreeMap<String, BTreeMap<String, String>>,
) -> Result<Option<Settings>, ConfigError> {
    let legacy = ini.get("AI").is_none_or(|v| v.is_empty());
    let section = if legacy { "OpenRouter" } else { "AI" };
    let get = |key| get_opt(ini, section, key);
    let boolean = |key, default| get(key).map_or(Ok(default), |v| parse_bool(section, key, v));
    if !boolean("enabled", false)? {
        return Ok(None);
    }
    Ok(Some(Settings {
        legacy,
        url: get("apiUrl")
            .unwrap_or(if legacy { OPEN_ROUTER } else { "" })
            .into(),
        key: get("apiKey").unwrap_or("").into(),
        model: get("model").unwrap_or("").into(),
        router_model: get("partyRouterModel").map(str::to_owned),
        temperature: get("temperature")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite()),
        reasoning: match get("reasoningEffort") {
            Some("low") => "low",
            Some("medium") => "medium",
            Some("high") => "high",
            _ => "off",
        },
        limit_field: match get("completionLimitParam") {
            Some("max_completion_tokens") => "max_completion_tokens",
            Some("max_tokens") => "max_tokens",
            _ if legacy => "max_completion_tokens",
            _ => "max_tokens",
        },
        strict: boolean("strictSchema", false)?,
        providers: get("providerOrder")
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        sort: get("providerSort").map(str::to_owned),
        fallback: boolean("allowFallbacks", true)?,
        parameters: boolean("requireParameters", true)?,
        concurrency: get("maxConcurrentRequests")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(32)
            .clamp(1, 128),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse_ini;
    fn conf(raw: &str) -> Option<Settings> {
        settings(&parse_ini(raw)).unwrap()
    }
    #[test]
    fn optional_no_key_local_endpoint_and_secondary_model() {
        assert!(conf("[OpenRouter]\napiKey=off").is_none());
        let mut cfg=conf("[OpenRouter]\nenabled=true\nmodel=legacy\napiKey=secret\n[AI]\nenabled=true\nmodel=l\napiUrl=http://127.0.0.1:9130/v1/chat/completions\nmaxConcurrentRequests=0").unwrap();
        assert!(cfg.endpoint().is_some());
        assert!(cfg.key().is_none());
        assert_eq!(cfg.limit_field, "max_tokens");
        assert_eq!(cfg.concurrency, 1);
        assert_eq!(cfg.router_model(), "l");
        cfg.apply_env(|name| match name {
            "L2NODE_AI_PARTY_ROUTER_MODEL" => Some("fast".into()),
            "OPENROUTER_API_KEY" => Some("wrong".into()),
            _ => None,
        });
        assert_eq!(cfg.router_model(), "fast");
        assert!(cfg.key().is_none());
        assert!(conf("[OpenRouter]\nenabled=true\n[AI]\nenabled=false").is_none());
    }
    #[test]
    fn remote_credential_stays_out_of_logs_and_local_overrides() {
        let mut cfg = conf("[OpenRouter]\nenabled=1\nmodel=foo").unwrap();
        assert!(cfg.endpoint().is_none());
        cfg.apply_env(|n| (n == "OPENROUTER_API_KEY").then(|| "secret".into()));
        assert!(cfg.endpoint().is_some());
        assert!(!format!("{cfg:?}").contains("secret"));
        cfg.apply_env(|n| match n {
            "L2NODE_AI_API_URL" => Some("http://[::1]:6000/v1/chat/completions".into()),
            "OPENROUTER_API_KEY" => Some("secret".into()),
            _ => None,
        });
        assert!(cfg.key().is_none());
        assert!(cfg.endpoint().is_some());
        for url in [
            "http://example.net/api",
            "https://key@example.net/api",
            "/path",
            "file:///dir",
        ] {
            cfg.url = url.into();
            assert!(cfg.endpoint().is_none());
        }
    }
}
