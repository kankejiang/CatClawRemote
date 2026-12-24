//! HTTP-01 质询响应服务器（`/.well-known/acme-challenge/<token>`）。

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// 仅在 ACME 签发期间运行的轻量 HTTP-01 响应器。
pub struct Http01Responder {
    addr: SocketAddr,
    tokens: Arc<RwLock<HashMap<String, String>>>,
    task: JoinHandle<()>,
}

impl Http01Responder {
    /// 启动响应器；生产环境通常绑定 `0.0.0.0:80`（需相应权限），测试可绑定回环随机端口。
    pub async fn start(bind: &str) -> Result<Self> {
        let listener = TcpListener::bind(bind)
            .await
            .with_context(|| format!("绑定 HTTP-01 质询响应服务器失败: {bind}"))?;
        let addr = listener.local_addr().context("读取 HTTP-01 监听地址失败")?;
        let tokens: Arc<RwLock<HashMap<String, String>>> = Arc::new(RwLock::new(HashMap::new()));
        let tokens_bg = Arc::clone(&tokens);
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _peer)) = listener.accept().await else {
                    break;
                };
                let tokens = Arc::clone(&tokens_bg);
                tokio::spawn(async move {
                    let response = build_response(&mut stream, &tokens).await;
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        Ok(Self { addr, tokens, task })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn add_token(&self, token: &str, key_authorization: &str) {
        self.tokens
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(token.to_string(), key_authorization.to_string());
    }

    pub fn remove_token(&self, token: &str) {
        self.tokens
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(token);
    }
}

impl Drop for Http01Responder {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn build_response(
    stream: &mut tokio::net::TcpStream,
    tokens: &Arc<RwLock<HashMap<String, String>>>,
) -> String {
    let mut buf = Vec::new();
    loop {
        if find_header_end(&buf).is_some() || buf.len() > 16 * 1024 {
            break;
        }
        let mut chunk = [0u8; 2048];
        match stream.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => return not_found(),
        }
    }
    let Some(header_end) = find_header_end(&buf) else {
        return not_found();
    };
    let head = String::from_utf8_lossy(&buf[..header_end]);
    let first_line = head.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method != "GET" && method != "HEAD" {
        return not_found();
    }
    let path = target.split('?').next().unwrap_or(target);
    let Some(token) = path.strip_prefix("/.well-known/acme-challenge/") else {
        return not_found();
    };
    let value = tokens
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(token)
        .cloned();
    match value {
        Some(key_authorization) => {
            let body = if method == "HEAD" {
                ""
            } else {
                &key_authorization
            };
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                key_authorization.len(),
                body
            )
        }
        None => not_found(),
    }
}

fn not_found() -> String {
    "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found"
        .to_string()
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|window| window == b"\r\n\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn serves_known_token_and_404_otherwise() {
        let responder = Http01Responder::start("127.0.0.1:0").await.unwrap();
        responder.add_token("tok123", "tok123.thumbprint");
        let addr = responder.local_addr();

        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(
                b"GET /.well-known/acme-challenge/tok123 HTTP/1.1\r\nHost: example.test\r\n\r\n",
            )
            .await
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.ends_with("tok123.thumbprint"));

        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(
                b"GET /.well-known/acme-challenge/missing HTTP/1.1\r\nHost: example.test\r\n\r\n",
            )
            .await
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 404 Not Found"));

        responder.remove_token("tok123");
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(
                b"GET /.well-known/acme-challenge/tok123 HTTP/1.1\r\nHost: example.test\r\n\r\n",
            )
            .await
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 404 Not Found"));
    }
}
