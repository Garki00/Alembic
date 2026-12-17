use super::*;
use crate::store::string;
use reqwest::{Client, Url};
use scraper::{Html, Selector};
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};

pub fn catalog() -> Vec<Value> {
    [
 ("fetch_url","Read a public HTTP(S) URL. Returns plain text without scripts.",json!({"url":{"type":"string"},"max_chars":{"type":"integer","minimum":0}}),"url"),
 ("web_search","Search the public web with Bing. Returns titles and URLs.",json!({"query":{"type":"string"},"max_results":{"type":"integer","minimum":0}}),"query"),
 ("download_file","Download a public URL to a workspace file. Overwrite requires a prior full read.",json!({"url":{"type":"string"},"path":{"type":"string"},"overwrite":{"type":"boolean"}}),"url")
 ].into_iter().map(|(name,description,properties,key)|json!({"name":name,"description":description,"network":true,"timeout":match name {"fetch_url"=>Some(60),"web_search"=>Some(45),_=>None},"defer":name=="download_file","read_only":name!="download_file","input_schema":{"type":"object","required":[key],"properties":properties,"additionalProperties":false}})).collect()
}
fn invalid() -> ToolError {
    ToolError::new(
        "invalid_url",
        "Expected a public HTTP(S) URL without credentials.",
    )
}
fn failed() -> ToolError {
    ToolError::new("request_failed", "Could not read the remote response.")
}
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => !matches!(
            v.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0 | 168, ..]
                | [192, 88, 99, _]
                | [198, 18 | 19 | 51, ..]
                | [203, 0, 113, _]
        ),
        IpAddr::V6(v) => {
            matches!(v.segments(), [0x2000..=0x3fff, ..])
                && !matches!(
                    v.segments(),
                    [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..] | [0x3fff, ..]
                )
        }
    }
}
fn parse(raw: &str) -> Result<Url> {
    let u = Url::parse(raw).map_err(|_| invalid())?;
    if !matches!(u.scheme(), "http" | "https") || !u.username().is_empty() || u.password().is_some()
    {
        return Err(invalid());
    }
    let h = u
        .host_str()
        .ok_or_else(invalid)?
        .trim_matches(['[', ']'])
        .trim_end_matches('.');
    if h == "localhost"
        || h.ends_with(".localhost")
        || h.parse::<IpAddr>().is_ok_and(|ip| !public(ip))
    {
        return Err(invalid());
    }
    Ok(u)
}
pub struct Plan {
    url: Url,
    pub path: Option<String>,
    token: Option<String>,
}
impl Plan {
    pub fn new(name: &str, args: &Value, cfg: &Value) -> Result<Self> {
        let mut token = None;
        let url = if name == "get_weather" {
            let missing = || {
                ToolError::new(
                    "missing_config",
                    "Configure QWeather host and signing credentials.",
                )
            };
            let get = |key: &str| {
                cfg[key]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(missing)
            };
            let host = get("QWEATHER_API_HOST")?;
            let mut url = parse(&format!("https://{host}/geo/v2/city/lookup"))?;
            if url.host_str() != Some(host) {
                return Err(invalid());
            }
            let city = string(&args["city"]).trim();
            if city.is_empty() {
                return Err(ToolError::new("bad_arguments", "Expected a city."));
            }
            url.query_pairs_mut()
                .append_pair("location", city)
                .append_pair("number", "1");
            let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::EdDSA);
            header.kid = Some(get("QWEATHER_KEY_ID")?.to_owned());
            let now = chrono::Utc::now().timestamp();
            let claims = json!({"iss":get("QWEATHER_DEVELOPER_ID")?,"sub":get("QWEATHER_PROJECT_ID")?,"iat":now-30,"exp":now+3500});
            let key = jsonwebtoken::EncodingKey::from_ed_pem(
                get("QWEATHER_PRIVATE_KEY")?.replace("\\n", "\n").as_bytes(),
            )
            .map_err(|_| missing())?;
            token = Some(jsonwebtoken::encode(&header, &claims, &key).map_err(|_| missing())?);
            url
        } else if name == "web_search" {
            if !matches!(string(&cfg["SEARCH_PROVIDER"]), "" | "bing") {
                return Err(ToolError::new(
                    "provider_unavailable",
                    "This search provider is not supported.",
                ));
            }

            let mut url = parse("https://cn.bing.com/search")?;
            let query = string(&args["query"]).trim();
            if query.is_empty() {
                return Err(ToolError::new("bad_arguments", "Expected a search query."));
            }
            url.query_pairs_mut().append_pair("q", query);
            url
        } else {
            parse(string(&args["url"]))?
        };
        let path = if name == "download_file" {
            let explicit = string(&args["path"]);
            Some(if explicit.is_empty() {
                url.path_segments()
                    .and_then(|mut s| s.next_back())
                    .filter(|n| !n.is_empty())
                    .unwrap_or("download.bin")
                    .to_string()
            } else {
                explicit.to_string()
            })
        } else {
            None
        };
        Ok(Self { url, path, token })
    }
    pub fn domain(&self) -> &str {
        self.url.host_str().unwrap()
    }
    pub async fn fetch(&self) -> Result<(Vec<u8>, bool)> {
        let host = self.domain().trim_matches(['[', ']']);
        let port = self.url.port_or_known_default().ok_or_else(invalid)?;
        let addrs: Vec<_> = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::net::lookup_host((host, port)),
        )
        .await
        .map_err(|_| failed())?
        .map_err(|_| failed())?
        .collect();
        // 固定已校验地址，禁用代理和重定向，避免审批后变更目标或二次解析到内网。
        if addrs.is_empty() || addrs.iter().any(|a| !public(a.ip())) {
            return Err(invalid());
        }
        if let Some(token) = &self.token {
            return Ok((weather(&self.url, &addrs, token).await?.into_bytes(), false));
        }
        request(
            &self.url,
            &addrs,
            if self.path.is_some() {
                16 << 20
            } else {
                2 << 20
            },
        )
        .await
    }
}
async fn request(url: &Url, addrs: &[SocketAddr], limit: usize) -> Result<(Vec<u8>, bool)> {
    get_bytes(url, addrs, limit, None).await
}
async fn weather(url: &Url, addrs: &[SocketAddr], token: &str) -> Result<String> {
    let query = async |target: &Url| -> Result<Value> {
        let (bytes, _) = get_bytes(target, addrs, 256 * 1024, Some(token)).await?;
        let data: Value = serde_json::from_slice(&bytes).map_err(|_| failed())?;
        if data["code"] != "200" {
            return Err(failed());
        }
        Ok(data)
    };
    let geo = query(url).await?;
    let id = geo["location"][0]["id"]
        .as_str()
        .ok_or_else(|| ToolError::new("city_not_found", "City not found."))?;
    let mut target = url.join("/v7/weather/now").map_err(|_| invalid())?;
    target.query_pairs_mut().append_pair("location", id);
    let data = query(&target).await?;
    if !data["now"].is_object() {
        return Err(failed());
    }
    Ok(data["now"].to_string())
}
async fn get_bytes(
    url: &Url,
    addrs: &[SocketAddr],
    limit: usize,
    token: Option<&str>,
) -> Result<(Vec<u8>, bool)> {
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .resolve_to_addrs(url.host_str().ok_or_else(invalid)?, addrs)
        .build()
        .map_err(|_| failed())?;
    let mut request = client.get(url.clone());
    if let Some(token) = token {
        request = request.bearer_auth(token)
    }
    let mut res = request.send().await.map_err(|_| failed())?;
    if !res.status().is_success() {
        return Err(failed());
    }
    let html = res
        .headers()
        .get("content-type")
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| s.contains("html"));
    let mut buf = vec![];
    while let Some(data) = res.chunk().await.map_err(|_| failed())? {
        if data.len() > limit - buf.len() {
            return Err(ToolError::new(
                "response_too_large",
                "Download exceeds size limit.",
            ));
        }
        buf.extend_from_slice(&data)
    }
    Ok((buf, html))
}
pub fn render(bytes: &[u8], html: bool, limit: u64) -> Result<String> {
    let text = std::str::from_utf8(bytes).map_err(|_| failed())?;
    let limit = if limit == 0 {
        12000
    } else {
        limit.min(32000) as usize
    };
    if !html {
        return Ok(text.chars().take(limit).collect());
    }
    let doc = Html::parse_document(text);
    let mut output = String::new();
    for node in doc.tree.nodes() {
        if let Some(t) = node.value().as_text()
            && !node.ancestors().any(|p| {
                p.value()
                    .as_element()
                    .is_some_and(|e| matches!(e.name(), "script" | "style" | "noscript" | "head"))
            })
        {
            for w in t.split_whitespace() {
                if !output.is_empty() {
                    output.push(' ')
                }
                output.push_str(w)
            }
            if output.len() > limit * 4 {
                break;
            }
        }
    }
    Ok(output.chars().take(limit).collect())
}
pub fn search_results(text: &str, n: u64) -> Result<String> {
    let doc = Html::parse_document(text);
    let sel = Selector::parse("li.b_algo h2 a[href]").unwrap();
    let rows = doc
        .select(&sel)
        .filter_map(|a| {
            let url = parse(a.attr("href")?).ok()?;
            Some(format!("{} — {url}", a.text().collect::<String>()))
        })
        .take(if n == 0 { 5 } else { n.min(20) as usize })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return Err(ToolError::new("no_results", "No search results found."));
    }
    Ok(bounded(rows))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrictions() {
        for url in [
            "file:///secret",
            "http://x:y@example.com",
            "http://127.1",
            "http://[::ffff:127.0.0.1]",
            "http://10.0.0.1",
            "http://169.254.169.254",
            "https://localhost.",
            "http://[fc00::1]",
        ] {
            assert!(parse(url).is_err(), "{url}");
        }
        assert_eq!(
            parse("https://example.com/a").unwrap().host_str(),
            Some("example.com")
        );
    }
    #[tokio::test]
    async fn replay() {
        use axum::{Router, response::Redirect, routing::get};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Router::new()
            .route(
                "/",
                get(|| async {
                    axum::response::Html(
                        "<body><script>hidden</script><h1>中文</h1><p>test</p></body>",
                    )
                }),
            )
            .route("/redirect", get(|| async { Redirect::temporary("/") }))
            .route("/large", get(|| async { "x".repeat(2000) }));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let url = parse(&format!("http://example.com:{}/", addr.port())).unwrap();
        let (body, html) = request(&url, &[addr], 1024).await.unwrap();
        assert!(html);
        assert_eq!(render(&body, html, 200).unwrap(), "中文 test");
        for path in ["redirect", "large"] {
            assert!(
                request(&url.join(path).unwrap(), &[addr], 1024)
                    .await
                    .is_err()
            )
        }
        let results = search_results(
            "<li class=b_algo><h2><a href='https://example.org/'>Example</a></h2></li>",
            1,
        )
        .unwrap();
        assert!(results.contains("Example"));
        server.abort();
    }
}
#[cfg(test)]
#[tokio::test]
async fn local_weather() {
    use axum::{Json, Router, routing::get};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app=Router::new().route("/geo/v2/city/lookup",get(||async{Json(json!({"code":"200","location":[{"id":"123"}]}))})).route("/v7/weather/now",get(|h:axum::http::HeaderMap,q:axum::extract::Query<std::collections::HashMap<String,String>>|async move{assert_eq!(h["authorization"],"Bearer offline");assert_eq!(q["location"],"123");Json(json!({"code":"200","now":{"temp":"18"}}))}));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let url = parse(&format!(
        "http://example.org:{}/geo/v2/city/lookup",
        addr.port()
    ))
    .unwrap();
    assert!(
        weather(&url, &[addr], "offline")
            .await
            .unwrap()
            .contains("18")
    );
    server.abort();
}
