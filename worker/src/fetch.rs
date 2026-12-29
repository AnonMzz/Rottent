// Shared transport for the isolated Linux worker and explicitly local indexers.
use crate::protocol::{MAX_FEED, MAX_TORRENT, WebResponse};
use base64::{Engine, prelude::BASE64_STANDARD};
use reqwest::{ClientBuilder, header::LOCATION};
use std::time::Duration;

pub async fn get(builder: ClientBuilder, url: &str, torrent: bool) -> WebResponse {
    match request(builder, url, torrent).await {
        Ok(response) => response,
        Err(e) if e.is_timeout() => WebResponse::Timeout,
        Err(_) => WebResponse::Unavailable,
    }
}

async fn request(builder: ClientBuilder, url: &str, torrent: bool) -> reqwest::Result<WebResponse> {
    let client = builder
        .no_proxy()
        .resolve("localhost", ([127, 0, 0, 1], 0).into())
        .user_agent("Rottent")
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        .build()?;
    let mut response = client.get(url).send().await?;
    if response.status().is_redirection()
        && let Some(location) = response
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
        && location.len() <= 65536
    {
        return Ok(WebResponse::Redirect(location.to_owned()));
    }
    if !response.status().is_success() {
        return Ok(WebResponse::Status(response.status().as_u16()));
    }
    let limit = if torrent { MAX_TORRENT } else { MAX_FEED };
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if data.len() + chunk.len() > limit {
            return Ok(WebResponse::TooLarge);
        }
        data.extend_from_slice(&chunk);
    }
    Ok(WebResponse::Data(BASE64_STANDARD.encode(data)))
}
