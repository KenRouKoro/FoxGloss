use super::*;
use async_trait::async_trait;
use foxgloss_core::translation::{
    BatchExecutionMode, ContextMemoryEntry, ExtractedKeyword, GlossaryTerm, TranslationContext,
    TranslationItem,
};
use foxgloss_llm::KeywordExtractor;

fn batch(texts: &[&str]) -> Batch {
    let mut request = single();
    request.items = texts
        .iter()
        .enumerate()
        .map(|(i, s)| TranslationItem {
            item_id: i.to_string(),
            source_text: s.to_string(),
            ..request.items[0].clone()
        })
        .collect();
    request
}

fn term(source: &str, target: &str) -> GlossaryTerm {
    GlossaryTerm {
        source: source.into(),
        target: target.into(),
        case_sensitive: true,
        note: None,
    }
}

fn keyword(s: &str) -> ExtractedKeyword {
    ExtractedKeyword {
        term: s.into(),
        suggested_target: None,
        category: None,
        confidence: 1.0,
        linked_item_ids: vec!["0".into()],
    }
}

struct Extract;

#[async_trait]
impl KeywordExtractor for Extract {
    async fn extract(
        &self,
        items: &[TranslationItem],
        context: &TranslationContext,
        cancel: CancellationToken,
    ) -> Result<Vec<ExtractedKeyword>, LlmError> {
        assert!(!cancel.is_cancelled());
        assert_eq!(items.len(), 2);
        assert_eq!(context.glossary.len(), 2);
        Ok(vec![keyword("FoxGloss")])
    }
}

#[tokio::test]
async fn packed_ndjson_reorders_rows_and_merges_context_and_keywords() {
    let server = listen().await;
    let mut cfg = config(&server, ProviderKind::Qwen);
    cfg.agent_profiles[0].glossary.push(term("Save", "保存"));
    let engine = engine(cfg).with_keyword_extractor(Arc::new(Extract));
    let mut request = batch(&["A\nB", "C"]);
    request.batch_policy.enable_keyword_prepass = true;
    request.context.domain_hint = Some("software".into());
    request.context.surrounding_summary = Some("editor".into());
    request.context.glossary.push(term("File", "文件"));
    request.context.extracted_keywords.push(keyword("prior"));
    request.context.recent_memory.push(ContextMemoryEntry {
        item_id: "old".into(),
        source_text: "Open".into(),
        translated_text: "打开".into(),
        timestamp_ms: 99,
    });
    let sse = format!(
        "{}{}{}",
        chat("{\"item_id\":\"1\",\"translated_"),
        chat("text\":\"丙\"}\r\n{\"item_id\":\"0\","),
        completed("\"translated_text\":\"甲\\n乙\"}")
    );
    let ((_, body), events) = tokio::join!(serve(&server, 200, &sse), translate(&engine, request));
    let system = body["messages"][0]["content"].as_str().unwrap();
    for part in [
        "NDJSON",
        "software",
        "editor",
        "保存",
        "文件",
        "prior",
        "FoxGloss",
        "打开",
        "auto -> zh",
    ] {
        assert!(system.contains(part), "{system}");
    }
    let lines: Vec<Value> = body["messages"][1]["content"]
        .as_str()
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["source_text"], "A\nB");
    assert!(
        matches!(&events[0],Event::KeywordsExtracted{keywords,..} if keywords==&[keyword("FoxGloss")])
    );
    assert!(matches!(&events[2],Event::ItemDelta{item_id,delta,..} if item_id=="1" && delta=="丙"));
    assert!(
        matches!(&events[3],Event::ItemFinished{item_id,translated_text,..} if item_id=="1" && translated_text=="丙")
    );
    assert!(
        matches!(&events[5],Event::ItemFinished{item_id,translated_text,..} if item_id=="0" && translated_text=="甲\n乙")
    );
    assert!(matches!(events[6], Event::BatchFinished { .. }));
}

#[tokio::test]
async fn invalid_unknown_duplicate_or_missing_rows_are_errors() {
    let server = listen().await;
    let engine = engine(config(&server, ProviderKind::Qwen));
    let row = r#"{"item_id":"1","translated_text":"丙"}"#;
    for input in [
        "bad".into(),
        row.into(),
        format!("{row}\n{row}"),
        row.replace('1', "3"),
    ] {
        let data = completed(&input);
        let (_, (result, events)) = tokio::join!(
            serve(&server, 200, &data),
            collect(&engine, batch(&["a", "b"]))
        );
        assert!(matches!(result, Err(LlmError::Parse(_))));
        assert!(matches!(events.last(), Some(Event::Error { .. })));
    }
}

fn parallel() -> Batch {
    let mut request = batch(&["甲", "乙", "丙", "丁戊己", "A", "B"]);
    let policy = &mut request.batch_policy;
    policy.execution_mode = BatchExecutionMode::ParallelChunks;
    policy.max_items_per_chunk = 2;
    policy.max_chars_per_chunk = 3;
    policy.max_concurrency = 2;
    request
}

#[tokio::test]
async fn parallel_chunks_obey_item_character_and_concurrency_limits() {
    let server = listen().await;
    let engine = engine(config(&server, ProviderKind::Qwen));
    let service = async {
        let mut chunks = Vec::new();
        for _ in 0..2 {
            let mut active = Vec::new();
            for _ in 0..2 {
                let (mut tcp, _) = server.accept().await.unwrap();
                let (_, data) = read_request(&mut tcp).await;
                let prompt = data["messages"][1]["content"].as_str().unwrap();
                let mut texts = String::new();
                let output = if prompt.starts_with('{') {
                    let mut lines = Vec::new();
                    for line in prompt.lines() {
                        let row: Value = serde_json::from_str(line).unwrap();
                        texts.push_str(row["source_text"].as_str().unwrap());
                        lines.push(
                            json!({"item_id":row["item_id"],"translated_text":"ok"}).to_string(),
                        );
                    }
                    lines.join("\n")
                } else {
                    texts.push_str(prompt);
                    "ok".into()
                };
                chunks.push(texts);
                active.push((tcp, output));
            }
            assert!(
                timeout(Duration::from_millis(40), server.accept())
                    .await
                    .is_err()
            );
            for (mut tcp, output) in active {
                let sse = format!(
                    "{}data: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":3,\"completion_tokens\":2}}}}\n\ndata: [DONE]\n\n",
                    chat(&output)
                );
                reply(&mut tcp, 200, &sse).await;
            }
        }
        chunks.sort();
        assert_eq!(chunks, ["AB", "丁戊己", "丙", "甲乙"]);
    };
    let (_, events) = timeout(LIMIT, async {
        tokio::join!(service, translate(&engine, parallel()))
    })
    .await
    .unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::Started { .. }))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::ItemFinished { .. }))
            .count(),
        6
    );
    assert!(matches!(
        events.last(),
        Some(Event::BatchFinished {
            prompt_tokens: Some(12),
            completion_tokens: Some(8),
            ..
        })
    ));
}

#[tokio::test]
async fn cancellation_drops_both_pending_http_requests() {
    let server = listen().await;
    let engine = engine(config(&server, ProviderKind::Qwen));
    let cancel = CancellationToken::new();
    let (tx, mut rx) = mpsc::channel(1);
    let service = async {
        let mut connections = Vec::new();
        for _ in 0..2 {
            let (mut tcp, _) = server.accept().await.unwrap();
            read_request(&mut tcp).await;
            connections.push(tcp);
        }
        cancel.cancel();
        for mut tcp in connections {
            assert_eq!(tcp.read(&mut [0]).await.unwrap(), 0);
        }
    };
    let run = engine.translate_batch_stream(parallel(), tx, cancel.clone());
    let (_, result) = timeout(LIMIT, async { tokio::join!(service, run) })
        .await
        .unwrap();
    assert!(matches!(result, Err(LlmError::Cancelled)));
    assert!(rx.recv().await.is_none());
}
