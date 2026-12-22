use serde_json::{Value, json};

use crate::common::TestApp;

async fn create_token(app: &TestApp) -> Value {
    let resp = app
        .client
        .post(app.url("/api/v1/tokens"))
        .json(&json!({"name": "laptop"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    resp.json().await.unwrap()
}

async fn post_json(app: &TestApp, path: &str, body: Value) -> Value {
    let resp = app
        .client
        .post(app.url(path))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "{path}: {}", resp.status());
    resp.json().await.unwrap()
}

/// A stateless MCP `tools/call` (protocol 2026-07-28), as Claude Code sends it.
async fn call_tool(
    app: &TestApp,
    token: Option<&str>,
    name: &str,
    arguments: Value,
) -> reqwest::Response {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": name,
            "arguments": arguments,
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1.0"},
                "io.modelcontextprotocol/clientCapabilities": {}
            }
        }
    });
    let mut req = reqwest::Client::new()
        .post(app.url("/mcp"))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", name)
        .json(&body);
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    req.send().await.unwrap()
}

/// The text of a successful tool result.
async fn tool_text(resp: reqwest::Response) -> String {
    assert_eq!(resp.status(), 200);
    let raw = resp.text().await.unwrap();
    // JSON response, or a single SSE `data:` event.
    let json_text = raw
        .lines()
        .find_map(|l| l.strip_prefix("data:"))
        .unwrap_or(&raw)
        .trim();
    let msg: Value = serde_json::from_str(json_text).unwrap_or_else(|e| panic!("{e}: {raw}"));
    assert!(msg.get("error").is_none(), "{msg}");
    assert_ne!(msg["result"]["isError"], true, "{msg}");
    msg["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no text: {msg}"))
        .to_string()
}

/// Garage > Hardware box > "M2 Washers".
async fn seed_inventory(app: &TestApp) -> String {
    let garage = post_json(app, "/api/v1/locations", json!({"name": "Garage"})).await;
    let boxed = post_json(
        app,
        "/api/v1/containers",
        json!({"parent_type": "location", "parent_id": garage["id"], "name": "Hardware box"}),
    )
    .await;
    let item = post_json(
        app,
        "/api/v1/items",
        json!({
            "parent_type": "container",
            "parent_id": boxed["id"],
            "name": "M2 Washers",
            "description": "Bag of stainless M2 flat washers",
        }),
    )
    .await;
    item["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn token_lifecycle() {
    let app = TestApp::spawn().await;

    let created = create_token(&app).await;
    let secret = created["token"].as_str().unwrap();
    assert!(secret.starts_with("sit_") && secret.len() > 40, "{secret}");
    assert_eq!(created["name"], "laptop");
    assert!(
        created["expires_at"].is_string(),
        "tokens expire by default"
    );

    let list: Value = app
        .client
        .get(app.url("/api/v1/tokens"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].get("token").is_none(), "secret is shown only once");

    let id = created["id"].as_str().unwrap();
    let resp = app
        .client
        .delete(app.url(&format!("/api/v1/tokens/{id}")))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 204);

    let resp = call_tool(
        &app,
        Some(secret),
        "search_inventory",
        json!({"query": "x"}),
    )
    .await;
    assert_eq!(resp.status(), 401, "revoked token must stop working");
}

#[tokio::test]
async fn token_endpoints_require_a_session() {
    let app = TestApp::spawn().await;
    let resp = reqwest::Client::new()
        .post(app.url("/api/v1/tokens"))
        .json(&json!({"name": "x"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
}

#[tokio::test]
async fn mcp_rejects_missing_or_unknown_token() {
    let app = TestApp::spawn().await;
    let resp = call_tool(&app, None, "search_inventory", json!({"query": "x"})).await;
    assert_eq!(resp.status(), 401);
    assert!(resp.headers().contains_key("www-authenticate"));

    let resp = call_tool(
        &app,
        Some("sit_nope"),
        "search_inventory",
        json!({"query": "x"}),
    )
    .await;
    assert_eq!(resp.status(), 401);
}

#[tokio::test]
async fn token_does_not_work_on_the_rest_api() {
    let app = TestApp::spawn().await;
    let secret = create_token(&app).await["token"]
        .as_str()
        .unwrap()
        .to_string();
    for path in ["/api/v1/search?q=x", "/api/v1/locations", "/api/v1/tokens"] {
        let resp = reqwest::Client::new()
            .get(app.url(path))
            .bearer_auth(&secret)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 401, "{path}");
    }
}

#[tokio::test]
async fn search_finds_item_with_its_location_path() {
    let app = TestApp::spawn().await;
    seed_inventory(&app).await;
    let secret = create_token(&app).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    // Words in a different order and case, one only a prefix of the name.
    let text = tool_text(
        call_tool(
            &app,
            Some(&secret),
            "search_inventory",
            json!({"query": "washer m2"}),
        )
        .await,
    )
    .await;
    assert!(text.contains("M2 Washers"), "{text}");
    assert!(text.contains("Garage > Hardware box"), "{text}");
}

#[tokio::test]
async fn search_with_no_match_says_so() {
    let app = TestApp::spawn().await;
    seed_inventory(&app).await;
    let secret = create_token(&app).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    let text = tool_text(
        call_tool(
            &app,
            Some(&secret),
            "search_inventory",
            json!({"query": "trombone"}),
        )
        .await,
    )
    .await;
    assert!(text.to_lowercase().contains("no matches"), "{text}");
}

#[tokio::test]
async fn search_tolerates_fts_syntax_in_queries() {
    let app = TestApp::spawn().await;
    seed_inventory(&app).await;
    let secret = create_token(&app).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    let text = tool_text(
        call_tool(
            &app,
            Some(&secret),
            "search_inventory",
            json!({"query": "\"M2\" AND (washer* OR NEAR"}),
        )
        .await,
    )
    .await;
    assert!(text.contains("M2 Washers"), "{text}");
}

#[tokio::test]
async fn get_item_returns_details_and_path() {
    let app = TestApp::spawn().await;
    let id = seed_inventory(&app).await;
    let secret = create_token(&app).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    let text = tool_text(call_tool(&app, Some(&secret), "get_item", json!({"id": id})).await).await;
    assert!(text.contains("stainless M2 flat washers"), "{text}");
    assert!(text.contains("Garage > Hardware box"), "{text}");
}

async fn legacy_post(app: &TestApp, token: &str, body: Value) -> Value {
    let resp = reqwest::Client::new()
        .post(app.url("/mcp"))
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-06-18")
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let raw = resp.text().await.unwrap();
    let json_text = raw
        .lines()
        .find_map(|l| l.strip_prefix("data:"))
        .unwrap_or(&raw)
        .trim()
        .to_string();
    serde_json::from_str(&json_text).unwrap_or_else(|e| panic!("{e}: {raw}"))
}

/// Clients on the 2025 protocol initialize first, then list tools.
#[tokio::test]
async fn legacy_initialize_and_list_tools() {
    let app = TestApp::spawn().await;
    let secret = create_token(&app).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    let init = legacy_post(
        &app,
        &secret,
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "test", "version": "1.0"}}}),
    )
    .await;
    assert_eq!(init["result"]["serverInfo"]["name"], "storeit", "{init}");

    let list = legacy_post(
        &app,
        &secret,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
    )
    .await;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("{list}"))
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"search_inventory") && names.contains(&"get_item"),
        "{names:?}"
    );
    for tool in list["result"]["tools"].as_array().unwrap() {
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");
    }
}

/// DNS-rebinding protection: only configured Host values are served.
#[tokio::test]
async fn unknown_host_header_is_rejected() {
    let app = TestApp::spawn().await;
    let secret = create_token(&app).await["token"]
        .as_str()
        .unwrap()
        .to_string();
    let resp = reqwest::Client::new()
        .post(app.url("/mcp"))
        .header("Host", "evil.example.com")
        .header("Accept", "application/json, text/event-stream")
        .bearer_auth(&secret)
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error(), "{}", resp.status());
}

/// Containers and locations are found too, and items placed directly in a
/// nested location show the full location chain.
#[tokio::test]
async fn search_covers_containers_locations_and_nested_locations() {
    let app = TestApp::spawn().await;
    let house = post_json(&app, "/api/v1/locations", json!({"name": "House"})).await;
    let attic = post_json(
        &app,
        "/api/v1/locations",
        json!({"name": "Attic", "parent_id": house["id"]}),
    )
    .await;
    post_json(
        &app,
        "/api/v1/containers",
        json!({"parent_type": "location", "parent_id": attic["id"], "name": "Xmas crate"}),
    )
    .await;
    post_json(
        &app,
        "/api/v1/items",
        json!({"parent_type": "location", "parent_id": attic["id"], "name": "Xmas tree", "quantity": 2}),
    )
    .await;
    let secret = create_token(&app).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    let text = tool_text(
        call_tool(
            &app,
            Some(&secret),
            "search_inventory",
            json!({"query": "xmas"}),
        )
        .await,
    )
    .await;
    assert!(
        text.contains("Xmas crate (container) — in House > Attic"),
        "{text}"
    );
    assert!(
        text.contains("Xmas tree (item, qty 2) — in House > Attic"),
        "{text}"
    );

    let text = tool_text(
        call_tool(
            &app,
            Some(&secret),
            "search_inventory",
            json!({"query": "attic"}),
        )
        .await,
    )
    .await;
    assert!(text.contains("Attic (location) — in House"), "{text}");

    let text = tool_text(
        call_tool(
            &app,
            Some(&secret),
            "search_inventory",
            json!({"query": "house"}),
        )
        .await,
    )
    .await;
    assert!(text.contains("House (location) — in top level"), "{text}");
}

#[tokio::test]
async fn get_item_rejects_bad_and_unknown_ids() {
    let app = TestApp::spawn().await;
    let secret = create_token(&app).await["token"]
        .as_str()
        .unwrap()
        .to_string();
    for id in ["not-a-uuid", "00000000-0000-0000-0000-00000000abcd"] {
        let resp = call_tool(&app, Some(&secret), "get_item", json!({"id": id})).await;
        assert_eq!(resp.status(), 200);
        let msg: Value = resp.json().await.unwrap();
        assert_eq!(msg["result"]["isError"], true, "{id}: {msg}");
    }
}
