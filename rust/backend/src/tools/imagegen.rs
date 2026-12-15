use super::*;
use crate::store::{list, string};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::multipart::{Form, Part};
pub fn spec() -> Value {
    json!({"name":"generate_image","read_only":false,"defer":true,"description":"Generate an image from a prompt or edit up to four workspace image references. Files are saved in .alembic/generated/.","input_schema":{"type":"object","required":["prompt"],"properties":{"prompt":{"type":"string","maxLength":4000},"size":{"type":"string"},"reference_images":{"type":"array","maxItems":4,"items":{"type":"string"}}}}})
}
pub fn selected(models: &Value) -> Option<(&Value, &str)> {
    let providers = list(&models["providers"]);
    providers
        .iter()
        .filter(|p| p["id"] == models["active_provider_id"])
        .chain(providers.iter())
        .find_map(|p| {
            list(&p["models"])
                .iter()
                .find(|m| m["kind"] == "image" && !string(&m["model"]).is_empty())
                .map(|m| (p, string(&m["model"])))
        })
}
fn failed() -> ToolError {
    ToolError::new(
        "image_generation_failed",
        "Image request failed or provider did not return base64 image data.",
    )
}
pub struct Image {
    request: reqwest::RequestBuilder,
    pub subjects: Vec<String>,
    pub event: Value,
}
impl Image {
    pub fn prepare(
        client: &reqwest::Client,
        models: &Value,
        ws: &Workspace,
        args: &Value,
    ) -> Result<Self> {
        let (provider, model) = selected(models).ok_or_else(|| {
            ToolError::new("image_model_unavailable", "Configure an image model first.")
        })?;
        let prompt = string(&args["prompt"]).trim();
        let size = string(&args["size"]).trim();
        let refs = list(&args["reference_images"]);
        if prompt.is_empty()
            || prompt.chars().count() > 4000
            || refs.len() > 4
            || args.get("reference_images").is_some_and(|a| !a.is_array())
        {
            return Err(ToolError::new(
                "bad_arguments",
                "Provide a prompt and up to four references.",
            ));
        }
        let base = string(&provider["base_url"])
            .trim_end_matches('/')
            .trim_end_matches("/v1");
        let route = if refs.is_empty() {
            "generations"
        } else {
            "edits"
        };
        let url =
            reqwest::Url::parse(&format!("{base}/v1/images/{route}")).map_err(|_| failed())?;
        let mut subjects = vec![
            url.host_str().ok_or_else(failed)?.to_owned(),
            ".alembic/generated".into(),
        ];
        let mut request = client
            .post(url)
            .timeout(std::time::Duration::from_secs(180));
        let key = string(&provider["api_key"]);
        if !key.is_empty() {
            request = request.bearer_auth(key)
        }
        if refs.is_empty() {
            let mut body = json!({"model":model,"prompt":prompt,"n":1});
            if !size.is_empty() {
                body["size"] = json!(size)
            }
            request = request.json(&body);
        } else {
            let mut form = Form::new()
                .text("prompt", prompt.to_owned())
                .text("model", model.to_owned());
            if !size.is_empty() {
                form = form.text("size", size.to_owned())
            }
            for path in refs {
                let entry = ws.resolve(string(path))?;
                subjects.push(entry.display());
                let (kind, bytes) = ws.image_data(&entry)?;
                let part = Part::bytes(bytes)
                    .file_name(entry.name())
                    .mime_str(&format!("image/{kind}"))
                    .map_err(|_| failed())?;
                form = form.part("image[]", part);
            }
            request = request.multipart(form)
        }
        Ok(Self {
            request,
            subjects,
            event: json!({"id":format!("img-{}",uuid::Uuid::new_v4()),"prompt":prompt,"size":size}),
        })
    }
    pub async fn execute(self, ws: &Workspace) -> Result<Value> {
        let mut response = self
            .request
            .send()
            .await
            .map_err(|_| failed())?
            .error_for_status()
            .map_err(|_| failed())?;
        let mut data = vec![];
        while let Some(chunk) = response.chunk().await.map_err(|_| failed())? {
            if data.len() + chunk.len() > 12_000_000 {
                return Err(failed());
            }
            data.extend_from_slice(&chunk)
        }
        let json: Value = serde_json::from_slice(&data).map_err(|_| failed())?;
        let bytes = STANDARD
            .decode(string(&json["data"][0]["b64_json"]))
            .map_err(|_| failed())?;
        if bytes.len() > 8_000_000 {
            return Err(failed());
        }
        let mut event = self.event;
        event["path"] = ws.generated(&bytes)?["path"].clone();
        event["status"] = json!("done");
        Ok(event)
    }
}
