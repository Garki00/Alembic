use crate::store::{list, pick, string};
use reqwest::{Client, RequestBuilder};
use serde_json::{Value as V, json};

pub fn mode(p: &V) -> &str {
    match string(&p["api_mode"]) {
        "" if matches!(string(&p["provider"]), "anthropic" | "claude") => "anthropic",
        "" => "openai",
        x => x,
    }
}
pub fn request(client: &Client, p: &V, model: &V, mut payload: V) -> RequestBuilder {
    let key = string(&p["api_key"]);
    let root = string(&p["base_url"]).trim_end_matches('/');
    let messages = list(&payload["messages"]);
    let tools = list(&payload["tools"]);
    let limit = model["max_output_tokens"].as_u64().filter(|n| *n > 0);
    let effort = match string(&model["thinking"]) {
        e @ ("low" | "high" | "max") if model["supports_reasoning"] == true => Some(e),
        _ => None,
    };
    let path = match mode(p) {
        "anthropic" => {
            let mut system = vec![];
            let mut history = vec![];
            for m in messages {
                match string(&m["role"]){
 "system"=>system.push(string(&m["content"])),
 "tool"=>history.push(json!({"role":"user","content":[{"type":"tool_result","tool_use_id":m["tool_call_id"],"content":m["content"],"is_error":string(&m["content"]).starts_with("Error:")}]})),
 _=>{
 let mut blocks=vec![];
 for part in list(&m["content"]){
 if part["type"]=="text"{blocks.push(part.clone())}
 else if let Some((mime,data))=string(&part["image_url"]["url"]).strip_prefix("data:").and_then(|s|s.split_once(";base64,")){
 blocks.push(json!({"type":"image","source":{"type":"base64","media_type":mime,"data":data}}))
 }
 }
 if !string(&m["content"]).is_empty(){blocks.push(json!({"type":"text","text":m["content"]}))}
 for c in list(&m["tool_calls"]){
 let f=&c["function"];
 blocks.push(json!({"type":"tool_use","id":c["id"],"name":f["name"],"input":serde_json::from_str::<V>(string(&f["arguments"])).unwrap_or_default()}))
 }
 if !blocks.is_empty(){history.push(json!({"role":m["role"],"content":blocks}))}
 }
 }
            }
            let mut body = pick(&payload, "model temperature stream");
            body["max_tokens"] = json!(limit.unwrap_or(8192));
            body["system"] = json!(system.join("\n"));
            body["messages"] = json!(history);
            if !tools.is_empty() {
                body["tools"]=json!(tools.iter().map(|t|{let f=&t["function"];json!({"name":f["name"],"description":f["description"],"input_schema":f["parameters"]})}).collect::<Vec<_>>())
            }
            let prefix = if root.ends_with("/v1") { "" } else { "/v1" };
            return client
                .post(format!("{root}{prefix}/messages"))
                .header("anthropic-version", "2023-06-01")
                .header("x-api-key", key)
                .json(&body);
        }
        "openai-responses" => {
            let mut input = vec![];
            for m in messages {
                if m["role"] == "tool" {
                    input.push(json!({"type":"function_call_output","call_id":m["tool_call_id"],"output":m["content"]}));
                    continue;
                }
                if m["content"].is_array() {
                    let parts = list(&m["content"])
                        .iter()
                        .map(|item| {
                            if item["type"] == "text" {
                                json!({"type":"input_text","text":item["text"]})
                            } else {
                                json!({"type":"input_image","image_url":item["image_url"]["url"]})
                            }
                        })
                        .collect::<Vec<_>>();
                    input.push(json!({"role":m["role"],"content":parts}))
                } else if !string(&m["content"]).is_empty() {
                    input.push(pick(m, "role content"))
                }
                for c in list(&m["tool_calls"]) {
                    input.push(json!({"type":"function_call","call_id":c["id"],"name":c["function"]["name"],"arguments":c["function"]["arguments"]}))
                }
            }
            let mut body = pick(&payload, "model temperature stream");
            body["input"] = json!(input);
            body["store"] = json!(false);
            body["max_output_tokens"] = json!(limit.unwrap_or(8192));
            if let Some(e) = effort {
                // Responses 与 Python 适配器一致，max 映射为 high，推理请求不发送采样温度。
                body.as_object_mut().unwrap().remove("temperature");
                body["reasoning"] = json!({"effort":if e=="max"{"high"}else{e},"summary":"auto"});
            }
            if !tools.is_empty() {
                body["tools"] = json!(
                    tools
                        .iter()
                        .map(|t| {
                            let mut f = t["function"].clone();
                            f["type"] = json!("function");
                            f
                        })
                        .collect::<Vec<_>>()
                )
            }
            payload = body;
            "responses"
        }
        _ => {
            if let Some(n) = limit {
                payload["max_tokens"] = json!(n)
            }
            if let Some(e) = effort {
                payload["reasoning_effort"] = json!(e)
            }
            "chat/completions"
        }
    };
    let req = client.post(format!("{root}/{path}")).json(&payload);
    if key.is_empty() {
        req
    } else {
        req.bearer_auth(key)
    }
}

#[derive(Default)]
pub struct Decoder {
    input: u64,
}
impl Decoder {
    pub fn decode(&mut self, mode: &str, v: V) -> Result<(V, bool), &'static str> {
        if mode == "openai" {
            return Ok((v, false));
        }
        let mut delta = json!({});
        let mut usage = V::Null;
        let mut end = false;
        let d = &v["delta"];
        let item = &v["item"];
        let block = &v["content_block"];
        match string(&v["type"]) {
            "error" | "response.failed" | "response.incomplete" => {
                return Err("上游生成失败或未完成。");
            }
            "response.output_text.delta" => delta["content"] = d.clone(),
            "response.reasoning_summary_text.delta" => delta["reasoning_content"] = d.clone(),
            "response.output_item.done" if item["type"] == "function_call" => {
                delta["tool_calls"] = json!([{"index":v["output_index"],"id":item["call_id"],"function":{"name":item["name"],"arguments":item["arguments"]}}])
            }
            "response.completed" => {
                usage = v["response"]["usage"].clone();
                end = true
            }
            "message_start" => {
                self.input = v["message"]["usage"]["input_tokens"].as_u64().unwrap_or(0)
            }
            "content_block_start" if block["type"] == "tool_use" => {
                delta["tool_calls"] =
                    json!([{"index":v["index"],"id":block["id"],"function":{"name":block["name"]}}])
            }
            "content_block_delta" => match string(&d["type"]) {
                "text_delta" => delta["content"] = d["text"].clone(),
                "thinking_delta" => delta["reasoning_content"] = d["thinking"].clone(),
                "input_json_delta" => {
                    delta["tool_calls"] =
                        json!([{"index":v["index"],"function":{"arguments":d["partial_json"]}}])
                }
                _ => {}
            },
            "message_delta" => {
                usage = v["usage"].clone();
                if usage.is_object() {
                    usage["input_tokens"] = json!(self.input)
                }
            }
            "message_stop" => end = true,
            _ => {}
        }
        if usage.is_object() {
            usage["prompt_tokens"] = usage["input_tokens"].clone();
            usage["completion_tokens"] = usage["output_tokens"].clone();
            usage["prompt_tokens_details"] = usage["input_tokens_details"].clone();
            usage["completion_tokens_details"] = usage["output_tokens_details"].clone()
        }
        Ok((json!({"choices":[{"delta":delta}],"usage":usage}), end))
    }
}
