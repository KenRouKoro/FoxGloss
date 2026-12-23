use std::{collections::HashSet, sync::Arc, time::Instant};

use async_trait::async_trait;
use foxgloss_core::{
    config::{AgentProfile, AppConfig, ModelProfile},
    secrets::{SecretError, SecretStore},
    translation::{
        BatchExecutionMode, BatchPolicy, TranslationBatchRequest, TranslationEvent as Event,
        TranslationItem,
    },
    transport::{TransportMode, WsProtocolPreset},
};
use futures_util::{StreamExt, TryStreamExt, stream};
use tokio::sync::mpsc;

use crate::{
    CancellationToken, ConnectionTest, KeywordExtractor, LlmError, TranslationEngine,
    frame::Usage,
    http::Http,
    output::{Events, Output},
    request::{Prompt, Request},
    ws::Pool,
};

pub struct LlmEngine {
    config: AppConfig,
    secrets: Arc<dyn SecretStore>,
    extractor: Option<Arc<dyn KeywordExtractor>>,
    ws: Pool,
    http: Http,
}

impl LlmEngine {
    pub fn new(config: AppConfig, secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            config,
            secrets,
            extractor: None,
            ws: Pool::default(),
            http: Http::default(),
        }
    }

    pub fn with_keyword_extractor(mut self, extractor: Arc<dyn KeywordExtractor>) -> Self {
        self.extractor = Some(extractor);
        self
    }

    /// 为使用内部 CA 的 HTTPS 服务添加根证书。
    pub fn with_http_root_certificate(mut self, cert: reqwest::Certificate) -> Self {
        self.http.root = Some(cert);
        self
    }

    fn agent(&self, id: &str) -> Result<&AgentProfile, LlmError> {
        self.config
            .agent_profiles
            .iter()
            .find(|a| a.id == id)
            .ok_or_else(|| LlmError::MissingConfig(format!("Agent {id}")))
    }

    fn model(&self, id: &str) -> Result<&ModelProfile, LlmError> {
        self.config
            .model_profiles
            .iter()
            .find(|m| m.id == id)
            .ok_or_else(|| LlmError::MissingConfig(format!("模型 {id}")))
    }

    fn key(&self, model: &ModelProfile) -> Result<Option<String>, LlmError> {
        model
            .secret_ref
            .as_deref()
            .map(|name| match self.secrets.get(name) {
                Err(SecretError::NotFound) => Err(LlmError::MissingSecret(name.into())),
                Err(err) => Err(err.into()),
                Ok(key) if key.is_empty() => Err(LlmError::MissingSecret(name.into())),
                Ok(key) => Ok(key),
            })
            .transpose()
    }

    async fn run(&self, req: &Request<'_>, out: &mut Output<'_>) -> Result<Usage, LlmError> {
        let transport = &req.profile.transport;
        match transport.mode {
            TransportMode::WebSocketOnly => self.ws.run(req, Some(out)).await,
            TransportMode::AutoWsThenHttp if transport.ws.is_some() => {
                match self.ws.run(req, Some(out)).await {
                    Err(LlmError::WsHandshake(_)) if transport.http_endpoint.is_some() => {
                        self.http.run(req, out).await
                    }
                    result => result,
                }
            }
            _ => self.http.run(req, out).await,
        }
    }

    async fn run_chunks(
        &self,
        jobs: &mut [(Request<'_>, Output<'_>)],
        limit: usize,
    ) -> Result<Vec<Usage>, LlmError> {
        let transport = &jobs[0].0.profile.transport;
        let mut http_only = false;
        if jobs.len() > 1
            && limit > 1
            && transport.mode != TransportMode::HttpSseOnly
            && let Some(ws) = &transport.ws
            && let WsProtocolPreset::OpenAiResponses { store } = ws.protocol_preset
        {
            match self.ws.multiplex(ws, store, jobs, limit).await {
                Err(LlmError::WsHandshake(_))
                    if transport.mode == TransportMode::AutoWsThenHttp
                        && transport.http_endpoint.is_some() =>
                {
                    http_only = true
                }
                result => return result,
            }
        }
        let tasks = jobs
            .iter_mut()
            .map(|(req, out)| async move {
                let usage = if http_only {
                    self.http.run(req, out).await?
                } else {
                    self.run(req, out).await?
                };
                out.finish().await?;
                Ok(usage)
            })
            .collect::<Vec<_>>();
        stream::iter(tasks)
            .buffer_unordered(limit)
            .try_collect()
            .await
    }

    async fn translate(
        &self,
        mut request: TranslationBatchRequest,
        events: &Events<'_>,
        cancel: CancellationToken,
    ) -> Result<(), LlmError> {
        let agent = self.agent(&request.agent_profile_id)?;
        let chunks = chunks(&request.items, &request.batch_policy)?;
        request.context.glossary.extend_from_slice(&agent.glossary);
        if request.batch_policy.enable_keyword_prepass
            && let Some(extractor) = &self.extractor
        {
            let keywords = extractor
                .extract(&request.items, &request.context, cancel)
                .await?;
            request
                .context
                .extracted_keywords
                .extend_from_slice(&keywords);
            events
                .send(Event::KeywordsExtracted {
                    request_id: request.request_id.clone(),
                    keywords,
                })
                .await?;
        }
        let limit = match request.batch_policy.execution_mode {
            BatchExecutionMode::SinglePromptPacked => 1,
            BatchExecutionMode::ParallelChunks => request.batch_policy.max_concurrency,
        };
        let prompts = chunks
            .iter()
            .map(|items| Prompt::translate(agent, &request, items))
            .collect::<Result<Vec<_>, _>>()?;
        let mut model = self.model(&agent.model_profile_id)?;
        let mut visited = HashSet::new();
        let mut remaining = Vec::new();
        let usage = loop {
            visited.insert(&model.id);
            let key = self.key(model)?;
            let mut jobs = prompts
                .iter()
                .zip(&chunks)
                .map(|(prompt, items)| {
                    let req = Request::new(model, prompt, key.as_deref())?;
                    Ok((req, Output::new(events, items)))
                })
                .collect::<Result<Vec<_>, LlmError>>()?;
            match self.run_chunks(&mut jobs, limit).await {
                Ok(usage) => break usage,
                Err(err) if err.is_retryable() && !jobs.iter().any(|(_, out)| out.has_output()) => {
                    remaining.extend(model.fallback_model_ids.iter().rev());
                    let Some(next) =
                        std::iter::from_fn(|| remaining.pop()).find(|id| !visited.contains(id))
                    else {
                        return Err(err);
                    };
                    model = self.model(next)?;
                }
                Err(err) => return Err(err),
            }
        };
        events
            .send(Event::BatchFinished {
                request_id: request.request_id,
                remote_response_id: if let [one] = usage.as_slice() {
                    one.id.clone()
                } else {
                    None
                },
                prompt_tokens: usage.iter().map(|u| u.input).sum(),
                completion_tokens: usage.iter().map(|u| u.output).sum(),
            })
            .await
    }
}

fn chunks<'a>(
    items: &'a [TranslationItem],
    policy: &BatchPolicy,
) -> Result<Vec<&'a [TranslationItem]>, LlmError> {
    if items.is_empty() {
        return Err(LlmError::InvalidConfig("翻译批次没有条目".into()));
    }
    let mut seen = HashSet::new();
    for item in items {
        if !seen.insert(&item.item_id) {
            return Err(LlmError::InvalidConfig(format!(
                "重复的 item_id {}",
                item.item_id
            )));
        }
    }
    if policy.execution_mode == BatchExecutionMode::SinglePromptPacked {
        return Ok(vec![items]);
    }
    if policy.max_items_per_chunk == 0
        || policy.max_chars_per_chunk == 0
        || policy.max_concurrency == 0
    {
        return Err(LlmError::InvalidConfig(
            "分块条数、字符数和并发数必须大于零".into(),
        ));
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut chars = 0;
    for (i, item) in items.iter().enumerate() {
        let len = item.source_text.chars().count();
        // item_id 是回填单位，单条超长时独占一块。
        if i > start
            && (i - start == policy.max_items_per_chunk || chars + len > policy.max_chars_per_chunk)
        {
            chunks.push(&items[start..i]);
            start = i;
            chars = 0;
        }
        chars += len;
    }
    chunks.push(&items[start..]);
    Ok(chunks)
}

#[async_trait]
impl TranslationEngine for LlmEngine {
    async fn translate_batch_stream(
        &self,
        request: TranslationBatchRequest,
        sink: mpsc::Sender<Event>,
        cancel: CancellationToken,
    ) -> Result<(), LlmError> {
        let id = request.request_id.clone();
        let events = Events::new(&id, &sink);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(LlmError::Cancelled),
            _ = sink.closed() => Err(LlmError::ReceiverClosed),
            result = async {
                let result = self.translate(request,&events,cancel.clone()).await;
                if let Err(err) = &result {
                    events.send(Event::Error{
                        request_id:id.clone(),item_id:None,message:err.to_string(),retryable:err.is_retryable(),
                    }).await?;
                }
                result
            } => result,
        }
    }

    async fn warmup(&self, agent_profile_id: &str) -> Result<(), LlmError> {
        let agent = self.agent(agent_profile_id)?;
        let model = self.model(&agent.model_profile_id)?;
        if model.transport.mode == TransportMode::HttpSseOnly
            || !model
                .transport
                .ws
                .as_ref()
                .is_some_and(|ws| ws.enable_warmup)
        {
            return Err(LlmError::InvalidConfig(
                "此模型未启用 WebSocket 预热".into(),
            ));
        }
        let prompt = Prompt::warmup(agent);
        let key = self.key(model)?;
        let req = Request::new(model, &prompt, key.as_deref())?;
        self.ws.run(&req, None).await?;
        Ok(())
    }

    async fn test_model_connection(
        &self,
        model_profile_id: &str,
        cancel: CancellationToken,
    ) -> Result<ConnectionTest, LlmError> {
        let start = Instant::now();
        let model = self.model(model_profile_id)?;
        let prompt = Prompt::probe();
        let key = self.key(model)?;
        let req = Request::new(model, &prompt, key.as_deref())?;
        let probe = TranslationBatchRequest::single(prompt.id, "", &prompt.user, "en");
        let (tx, mut rx) = mpsc::channel(1);
        let events = Events::new(prompt.id, &tx);
        let mut out = Output::new(&events, &probe.items);
        let send = async {
            self.run(&req, &mut out).await?;
            out.finish().await
        };
        tokio::pin!(send);
        let mut transport_used = String::new();
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(LlmError::Cancelled),
                Some(event) = rx.recv() => match event {
                    Event::Started{transport_used:name,..} => transport_used = name,
                    Event::ItemDelta{..} | Event::ReasoningDelta{..} | Event::ReasoningStarted{..} => return Ok(ConnectionTest{transport_used,ttft:start.elapsed()}),
                    _ => {}
                },
                result = &mut send => {
                    result?;
                    return Err(LlmError::Parse("测试请求没有返回文本".into()));
                }
            }
        }
    }
}
