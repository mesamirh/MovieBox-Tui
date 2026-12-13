use moviebox_tui::providers::addons::AddonClient;
use std::collections::HashMap;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_server(
    routes: HashMap<String, (u16, String)>,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let routes = routes.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let mut request = String::new();
                for _ in 0..16 {
                    match tokio::time::timeout(
                        std::time::Duration::from_millis(500),
                        socket.read(&mut buf),
                    )
                    .await
                    {
                        Ok(Ok(0)) | Err(_) => break,
                        Ok(Ok(n)) => {
                            request.push_str(&String::from_utf8_lossy(&buf[..n]));
                            if request.contains("\r\n\r\n") {
                                break;
                            }
                        }
                        Ok(Err(_)) => break,
                    }
                }
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, body) = routes
                    .get(&path)
                    .cloned()
                    .unwrap_or_else(|| (404, "not found".to_string()));
                let reason = match status {
                    200 => "OK",
                    404 => "Not Found",
                    _ => "Error",
                };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

#[tokio::test]
async fn fetch_manifest_from_local_server() {
    let manifest = include_str!("fixtures/addons/manifest.json").to_string();
    let mut routes = HashMap::new();
    routes.insert("/manifest.json".to_string(), (200, manifest));
    let (base, server) = spawn_server(routes).await;

    let client = AddonClient::new();
    let fetched = client
        .fetch_manifest(&format!("{base}/manifest.json"))
        .await
        .expect("local manifest served");
    assert_eq!(fetched.id, "org.stremio.cinemeta");
    assert_eq!(fetched.name, "Cinemeta");
    server.abort();
}

#[tokio::test]
async fn fetch_manifest_http_error_and_bad_json_are_errors() {
    let mut routes = HashMap::new();
    routes.insert("/manifest.json".to_string(), (200, "{not json".to_string()));
    let (base, server) = spawn_server(routes).await;

    let client = AddonClient::new();
    let err = client
        .fetch_manifest(&format!("{base}/manifest.json"))
        .await
        .expect_err("invalid JSON must fail");
    assert!(err.contains("parse"), "unexpected error: {err}");
    server.abort();

    let (base, server) = spawn_server(HashMap::new()).await;
    let err = client
        .fetch_manifest(&format!("{base}/manifest.json"))
        .await
        .expect_err("404 must fail");
    assert!(err.contains("404"), "unexpected error: {err}");
    server.abort();
}
