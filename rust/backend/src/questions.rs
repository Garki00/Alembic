use crate::{
    Result, ToolError,
    store::{list, string},
};
use serde_json::{Value as V, json};
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tokio::sync::oneshot;
#[derive(Default)]
pub struct Questions(Mutex<HashMap<String, Option<oneshot::Sender<String>>>>);
struct Ticket<'a>(&'a Questions, String, bool);
impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        if !self.2 {
            self.0.0.lock().unwrap().remove(&self.1);
        }
    }
}
impl Questions {
    pub fn answer(&self, id: &str, answer: String) -> Option<bool> {
        match self.0.lock().unwrap().remove(id)? {
            None => Some(true),
            Some(tx) => tx.send(answer).ok().map(|_| false),
        }
    }
    pub async fn ask(&self, tx: &crate::chat::Events, args: &V) -> Result<String> {
        use crate::chat::send;
        let id = uuid::Uuid::new_v4().to_string();
        let question = string(&args["question"]).trim();
        let options = list(&args["options"]);
        let free = args["allow_free_text"] != false;
        if question.is_empty()
            || (!free && options.is_empty())
            || options.iter().any(|v| string(v).trim().is_empty())
        {
            return Err(ToolError::new(
                "bad_arguments",
                "Provide a question and valid answer options.",
            ));
        }
        let (reply, mut answer) = oneshot::channel();
        self.0.lock().unwrap().insert(id.clone(), Some(reply));
        let mut ticket = Ticket(self, id.clone(), false);
        let timed = std::env::var("QUESTION_MODE").as_deref() == Ok("timed");
        let seconds = std::env::var("QUESTION_TIMEOUT")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(60);
        send(tx,"question",json!({"id":id,"question":question,"options":options,"allow_free_text":free,"timed":timed&&seconds>=0})).await;
        if timed && seconds >= 0 {
            if let Ok(value) =
                tokio::time::timeout(Duration::from_secs(seconds as u64), &mut answer).await
            {
                return return_answer(value, free, options);
            }
            let expired = {
                let mut pending = self.0.lock().unwrap();
                if let Some(slot) = pending.get_mut(&id) {
                    *slot = None;
                    true
                } else {
                    false
                }
            };
            if expired {
                ticket.2 = true;
                send(tx, "question_timeout", json!({"id":id})).await;
                return Ok(format!(
                    "Question {id} is pending. No answer has been received."
                ));
            }
        }
        return_answer(answer.await, free, options)
    }
}
fn return_answer(
    value: std::result::Result<String, oneshot::error::RecvError>,
    free: bool,
    options: &[V],
) -> Result<String> {
    value
        .ok()
        .filter(|v| !v.is_empty() && (free || options.iter().any(|o| o == v)))
        .ok_or_else(|| ToolError::new("unanswered", "No valid answer received."))
}
