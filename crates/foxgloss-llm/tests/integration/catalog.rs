use super::*;
use foxgloss_llm::catalog::list_models;

#[tokio::test]
async fn gemini_paginates_filters_and_keeps_auth_on_the_same_origin() {
    let server = listen().await;
    let endpoint = format!(
        "http://{}/v1beta/models/{{{{model}}}}:streamGenerateContent?alt=sse",
        server.local_addr().unwrap()
    );
    let compat = Default::default();
    let serve_pages = async {
        for (suffix, body) in [
            (
                "",
                r#"{"models":[{"name":"models/flash","supportedGenerationMethods":["generateContent"]},{"name":"models/embed","supportedGenerationMethods":["embedContent"]}],"nextPageToken":"a+b"}"#,
            ),
            (
                "&pageToken=a%2Bb",
                r#"{"models":[{"name":"models/pro"},{"name":"models/flash"}]}"#,
            ),
        ] {
            let (headers, _) = serve(&server, 200, body).await;
            assert!(
                headers.starts_with(&format!("GET /v1beta/models?pageSize=100{suffix} HTTP/1.1"))
            );
            let headers = headers.to_ascii_lowercase();
            assert!(headers.contains("x-goog-api-key: test"));
            assert!(!headers.contains("authorization:"));
        }
    };
    let (ids, _) = timeout(LIMIT, async {
        tokio::join!(
            list_models(ProviderKind::Gemini, &endpoint, &compat, Some("test")),
            serve_pages
        )
    })
    .await
    .unwrap();
    assert_eq!(ids.unwrap(), ["flash", "pro"]);
}

#[tokio::test]
async fn catalog_handles_custom_prefix_query_and_failures() {
    let server = listen().await;
    let endpoint = format!(
        "http://{}/proxy/v1/responses?key={{{{api_key}}}}",
        server.local_addr().unwrap()
    );
    let compat = Default::default();
    for (status, body) in [
        (200, r#"{"data":[{"id":"b"},{"id":"a"}]}"#),
        (200, r#"{"data":[]}"#),
        (200, "<html>test-secret</html>"),
        (401, "test-secret"),
    ] {
        let (ids, (headers, _)) = timeout(LIMIT, async {
            tokio::join!(
                list_models(
                    ProviderKind::OpenAiResponses,
                    &endpoint,
                    &compat,
                    Some("test-secret/+")
                ),
                serve(&server, status, body)
            )
        })
        .await
        .unwrap();
        assert!(headers.starts_with("GET /proxy/v1/models?key=test-secret%2F%2B HTTP/1.1"));
        assert!(!headers.to_lowercase().contains("authorization:"));
        if body.contains("\"id\"") {
            assert_eq!(ids.unwrap(), ["a", "b"]);
        } else {
            let err = ids.unwrap_err();
            assert!(!err.to_string().contains("test-secret"));
            if status == 401 {
                assert!(matches!(err, LlmError::HttpStatus(401)));
            }
        }
    }
}
