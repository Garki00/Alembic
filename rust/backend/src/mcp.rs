use super::*;
#[path = "mcp_transport.rs"]
mod transport;
use crate::ToolError;
use rmcp::{
    ServiceExt,
    model::CallToolRequestParams,
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
fn failed() -> ToolError {
    ToolError::new(
        "mcp_unavailable",
        "MCP server unavailable or invalid response.",
    )
}
fn fingerprint(cfg: &V) -> String {
    format!("{:x}", Sha256::digest(cfg.to_string()))
}
pub(super) fn validate(cfg: &V) -> Result<()> {
    if cfg["deleted"] == true || !cfg["oauth"].is_null() {
        return Err(INVALID);
    }
    #[cfg(windows)]
    if cfg["transport"] == "stdio" {
        let path = FsPath::new(string(&cfg["command"]));
        if !path.is_absolute()
            || !path.is_file()
            || !regular(path)
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            || cfg.get("args").is_some_and(|v| {
                !v.is_array()
                    || list(v)
                        .iter()
                        .any(|a| !a.is_string() || string(a).contains('\0'))
            })
            || cfg.get("env").is_some_and(|v| {
                v.as_object().is_none_or(|o| {
                    o.iter().any(|(k, v)| {
                        k.is_empty()
                            || k.contains(['=', '\0'])
                            || !v.is_string()
                            || string(v).contains('\0')
                    })
                })
            })
        {
            return Err(INVALID);
        }
        return Ok(());
    }
    http_config(cfg).map(|_| ())
}
fn http_config(cfg: &V) -> Result<StreamableHttpClientTransportConfig> {
    if !matches!(string(&cfg["transport"]), "streamable_http" | "sse") || cfg["deleted"] == true {
        return Err(INVALID);
    }
    let raw = string(&cfg["url"]);
    let url = reqwest::Url::parse(raw).map_err(|_| INVALID)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https"
            || url.scheme() == "http"
                && matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost")))
    {
        return Err(INVALID);
    }
    let mut headers = HashMap::new();
    if let Some(values) = cfg.get("headers") {
        for (k, v) in values.as_object().ok_or(INVALID)? {
            let key = reqwest::header::HeaderName::from_bytes(k.as_bytes()).map_err(|_| INVALID)?;
            if matches!(
                key.as_str(),
                "host" | "content-length" | "transfer-encoding" | "connection"
            ) {
                return Err(INVALID);
            }
            let mut value = reqwest::header::HeaderValue::from_str(v.as_str().ok_or(INVALID)?)
                .map_err(|_| INVALID)?;
            value.set_sensitive(true);
            headers.insert(key, value);
        }
    }
    Ok(StreamableHttpClientTransportConfig::with_uri(raw.to_owned()).custom_headers(headers))
}
async fn rpc(s: &Server, cfg: &V, call: Option<(&str, &V)>) -> crate::Result<V> {
    validate(cfg).map_err(|_| failed())?;
    let timeout =
        std::time::Duration::from_secs(cfg["timeout"].as_u64().unwrap_or(15).clamp(1, 120));
    tokio::time::timeout(timeout, async {
        let client = match string(&cfg["transport"]) {
            "sse" => ().serve(transport::sse(&s.client, cfg).await?).await,
            #[cfg(windows)]
            "stdio" => ().serve(transport::stdio(s, cfg)?).await,
            _ => {
                ().serve(StreamableHttpClientTransport::with_client(
                    s.client.clone(),
                    http_config(cfg).map_err(|_| failed())?,
                ))
                .await
            }
        }
        .map_err(|_| failed())?;
        let value = if let Some((name, args)) = call {
            let params = CallToolRequestParams::new(name.to_owned())
                .with_arguments(args.as_object().ok_or_else(failed)?.clone());
            let result = client.call_tool(params).await.map_err(|_| failed())?;
            if result.is_error == Some(true) {
                return Err(ToolError::new("mcp_failed", "MCP tool returned an error."));
            }
            json!(result)
        } else {
            json!(
                client
                    .list_all_tools_with_max_pages(8)
                    .await
                    .map_err(|_| failed())?
                    .items
            )
        };
        let _ = client.cancel().await;
        Ok(value)
    })
    .await
    .map_err(|_| failed())?
}
pub(crate) async fn catalog(s: &Server) -> Result<Vec<V>> {
    let settings = config(&s.db)?;
    let configs = settings.value["mcp"].as_object().ok_or(BAD)?;
    let mut result = Vec::new();
    for (id, cfg) in configs {
        if cfg["enabled"] != true || validate(cfg).is_err() {
            continue;
        }
        let Ok(rows) = rpc(s, cfg, None).await else {
            continue;
        };
        let host = if cfg["transport"] == "stdio" {
            string(&cfg["command"]).to_string()
        } else {
            reqwest::Url::parse(string(&cfg["url"]))
                .map_err(|_| BAD)?
                .host_str()
                .ok_or(BAD)?
                .to_owned()
        };
        for row in list(&rows).iter().take(128) {
            let tool = string(&row["name"]);
            let name = format!("mcp__{id}__{tool}");
            if name.len() > 64
                || tool.is_empty()
                || id.contains("__")
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
                || !row["inputSchema"].is_object()
            {
                continue;
            }
            result.push(json!({"name":name,"description":string(&row["description"]),"input_schema":row["inputSchema"],"defer":true,"read_only":false,"mcp":id,"remote":tool,"host":host,"fingerprint":fingerprint(cfg)}));
        }
    }
    Ok(result)
}
fn current(s: &Server, t: &V) -> crate::Result<V> {
    let settings = config(&s.db).map_err(|_| failed())?;
    let cfg = &settings.value["mcp"][string(&t["mcp"])];
    if cfg["enabled"] != true || t["fingerprint"] != fingerprint(cfg) {
        return Err(failed());
    }
    Ok(cfg.clone())
}
pub(crate) fn enabled(s: &Server, t: &V) -> bool {
    current(s, t).is_ok()
}
pub(crate) async fn call(s: &Server, t: &V, args: &V) -> crate::Result<String> {
    let cfg = current(s, t)?;
    let result = rpc(s, &cfg, Some((string(&t["remote"]), args))).await?;
    Ok(result.to_string().chars().take(32000).collect())
}
