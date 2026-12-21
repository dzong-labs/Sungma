//! Author's pages against the BFF's fake identity provider, through a
//! browser that keeps its cookie.

use std::sync::Arc;

use axum::{
    body::Body,
    http::{Response, StatusCode, header},
};
use bounded_clock::ManualTime;
use http_body_util::BodyExt;
use sungma_bff::{
    Bff,
    testkit::{Browser, FakeIdp, SUBJECT, location},
};
use tower_sessions::MemoryStore;

/// 2027-01-15, in nanoseconds since the Unix epoch.
const START: u64 = 1_800_000_000_000_000_000;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// The fake identity provider, and a browser on Author.
async fn setup() -> TestResult<(FakeIdp, Browser)> {
    let time = Arc::new(ManualTime::new(START));
    let idp = FakeIdp::start(time.clone()).await?;
    let bff = Bff::discover(idp.config(), time).await?;
    let app = sungma_author::app(&bff, "Rauthy".to_owned(), MemoryStore::default());
    Ok((idp, Browser::new(app)?))
}

async fn text(response: Response<Body>) -> TestResult<String> {
    let body = response.into_body().collect().await?.to_bytes();
    Ok(String::from_utf8(body.to_vec())?)
}

fn content_type(response: &Response<Body>) -> TestResult<&str> {
    Ok(response
        .headers()
        .get(header::CONTENT_TYPE)
        .ok_or("no Content-Type")?
        .to_str()?)
}

#[tokio::test]
async fn home_sends_a_person_who_isnt_signed_in_to_sign_in() -> TestResult {
    let (_idp, mut browser) = setup().await?;
    let response = browser.get("/").await?;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response)?, "/signin");
    Ok(())
}

#[tokio::test]
async fn the_sign_in_page_starts_a_sign_in_at_the_identity_provider() -> TestResult {
    let (_idp, mut browser) = setup().await?;
    let response = browser.get("/signin").await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(content_type(&response)?.starts_with("text/html"));
    let page = text(response).await?;
    assert!(page.contains(r#"hx-post="/auth/login">Sign in with Rauthy</button>"#));
    assert!(page.contains(r#"<script src="/static/htmx.min.js""#));
    assert!(page.contains(concat!("Author ", env!("CARGO_PKG_VERSION"))));
    Ok(())
}

#[tokio::test]
async fn signing_in_lands_on_home() -> TestResult {
    let (_idp, mut browser) = setup().await?;
    let callback = browser.sign_in().await?;
    assert_eq!(location(&callback)?, "/");
    let response = browser.get("/").await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(content_type(&response)?.starts_with("text/html"));
    let page = text(response).await?;
    assert!(page.contains("<h2>Alice Example</h2>"));
    assert!(page.contains("<summary>alice<svg"));
    assert!(page.contains(&format!(r#"<code title="{SUBJECT}">…alice</code>"#)));
    assert!(page.contains(&format!(r#"data-copy="{SUBJECT}""#)));
    Ok(())
}

#[tokio::test]
async fn home_signs_out_at_the_identity_provider() -> TestResult {
    let (idp, mut browser) = setup().await?;
    browser.sign_in().await?;
    let page = text(browser.get("/").await?).await?;
    assert!(page.contains(r#"hx-post="/auth/logout">Sign out</button>"#));
    let signed_out = browser.post("/auth/logout", true).await?;
    let target = signed_out
        .headers()
        .get("hx-redirect")
        .ok_or("no HX-Redirect")?
        .to_str()?;
    assert!(target.starts_with(&format!("{}/end_session", idp.issuer())));
    assert_eq!(location(&browser.get("/").await?)?, "/signin");
    Ok(())
}

#[tokio::test]
async fn home_escapes_what_the_id_token_holds() -> TestResult {
    let (idp, mut browser) = setup().await?;
    idp.behave(|behavior| behavior.subject = r#""><script>x()</script>"#.to_owned());
    browser.sign_in().await?;
    let page = text(browser.get("/").await?).await?;
    assert!(!page.contains("<script>x()"));
    assert!(page.contains(r#"title="&#34;&#62;&#60;script&#62;"#));
    Ok(())
}

#[tokio::test]
async fn the_pages_files_are_served_as_what_they_are() -> TestResult {
    let (_idp, mut browser) = setup().await?;
    for (path, kind, start) in [
        ("/static/htmx.min.js", "text/javascript", &b"var htmx="[..]),
        ("/static/author.js", "text/javascript", b"// Copies"),
        ("/static/author.css", "text/css", b":root {"),
        ("/static/sungma.png", "image/png", b"\x89PNG"),
    ] {
        let response = browser.get(path).await?;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(content_type(&response)?, kind, "{path}");
        let body = response.into_body().collect().await?.to_bytes();
        assert!(body.starts_with(start), "{path}");
    }
    Ok(())
}
