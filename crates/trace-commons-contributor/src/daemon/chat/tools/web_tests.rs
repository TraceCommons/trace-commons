use std::collections::HashSet;
use std::net::IpAddr;

use reqwest::Url;
use uuid::Uuid;

use super::*;
use crate::daemon::chat::store::{
    ChatMessage, ChatMessageStatus, ChatMessageWithAttachments, ToolResultView,
};

#[test]
fn ip_ranges_are_classified() {
    let non_public = [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "192.0.2.1",
        "198.51.100.1",
        "203.0.113.1",
        "224.0.0.1",
        "255.255.255.255",
        "::1",
        "::",
        "fe80::1",
        "fd00::1",
        "fc00::1",
        "2001:db8::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "64:ff9b::a00:1",
    ];
    for s in non_public {
        let ip: IpAddr = s.parse().unwrap();
        assert!(!is_public_ip(ip), "expected {s} to be non-public");
    }

    let public = ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"];
    for s in public {
        let ip: IpAddr = s.parse().unwrap();
        assert!(is_public_ip(ip), "expected {s} to be public");
    }
}

#[tokio::test]
async fn fetch_refuses_urls_outside_the_allowed_set_and_private_hosts() {
    // Listener that fails if anything connects to it.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let local_url = format!("http://127.0.0.1:{port}/secret");

    let empty: HashSet<NormalizedUrl> = HashSet::new();
    assert_eq!(
        fetch_page("https://example.com/unlisted", &empty).await,
        Err(WebError::UrlNotAllowed)
    );

    // Even when 127.0.0.1 is in the allowed set, private host check refuses before connect.
    let mut with_local = HashSet::new();
    with_local.insert(NormalizedUrl::parse(&local_url).unwrap());
    assert_eq!(
        fetch_page(&local_url, &with_local).await,
        Err(WebError::PrivateHost)
    );

    assert_eq!(
        fetch_page("file:///etc/passwd", &empty).await,
        Err(WebError::InvalidUrl)
    );

    // Userinfo trap is refused even if present.
    assert_eq!(
        fetch_page("https://example.com@evil.com/", &empty).await,
        Err(WebError::UrlHasUserinfo)
    );
    assert_eq!(
        NormalizedUrl::parse("https://example.com@evil.com/"),
        Err(WebError::UrlHasUserinfo)
    );

    // Normalization matches scheme/host case and drops fragment.
    assert_eq!(
        NormalizedUrl::parse("HTTPS://Example.COM/a#x").unwrap(),
        NormalizedUrl::parse("https://example.com/a").unwrap()
    );
}

#[test]
fn redirects_are_checked_per_hop() {
    let mut allowed = HashSet::new();
    allowed.insert(NormalizedUrl::parse("https://allowed.example/page").unwrap());

    let prev = Url::parse("https://start.example/a").unwrap();
    let same_host = Url::parse("https://start.example/b").unwrap();
    let cross_allowed = Url::parse("https://allowed.example/page").unwrap();
    let cross_unlisted = Url::parse("https://evil.example/steal").unwrap();
    let ftp = Url::parse("ftp://start.example/file").unwrap();
    let private = Url::parse("http://127.0.0.1/admin").unwrap();

    assert!(redirect_allowed(&prev, &same_host, 1, &allowed));
    assert!(redirect_allowed(&prev, &cross_allowed, 2, &allowed));
    assert!(!redirect_allowed(&prev, &cross_unlisted, 1, &allowed));
    assert!(!redirect_allowed(
        &prev,
        &same_host,
        MAX_REDIRECTS + 1,
        &allowed
    ));
    assert!(!redirect_allowed(&prev, &ftp, 1, &allowed));
    assert!(!redirect_allowed(&prev, &private, 1, &allowed));
}

#[test]
fn allowed_urls_come_from_search_results_and_user_messages_only() {
    fn msg(role: &str, content: &str, tool_name: Option<&str>) -> ChatMessageWithAttachments {
        ChatMessageWithAttachments {
            message: ChatMessage {
                id: Uuid::new_v4(),
                seq: 1,
                role: role.to_string(),
                content: content.to_string(),
                model_id: None,
                tier: None,
                status: ChatMessageStatus::Complete,
                error_label: None,
                created_at: "2026-12-08T00:00:00Z".to_string(),
                attachments: vec![],
                receipt_summary: None,
                turn_id: None,
                tool_calls: None,
                tool: tool_name.map(|n| ToolResultView {
                    tool_call_id: "c1".into(),
                    name: n.into(),
                    class: "read".into(),
                    target: None,
                    outcome: "ran".into(),
                }),
            },
            attachment_contents: vec![],
            reasoning_content: None,
        }
    }

    let history = vec![
        msg("user", "Check https://user.example/doc.", None),
        msg("assistant", "See https://assistant.example/injected", None),
        msg("tool", "https://file.example/injected", Some("read_file")),
        msg(
            "tool",
            r#"[{"title":"Hit","url":"https://search.example/hit","snippet":"ok"}]"#,
            Some("web_search"),
        ),
    ];

    let set = allowed_urls(&history);
    assert!(set.contains(&NormalizedUrl::parse("https://user.example/doc").unwrap()));
    assert!(set.contains(&NormalizedUrl::parse("https://search.example/hit").unwrap()));
    assert!(!set.contains(&NormalizedUrl::parse("https://assistant.example/injected").unwrap()));
    assert!(!set.contains(&NormalizedUrl::parse("https://file.example/injected").unwrap()));
}

#[test]
fn html_to_text_drops_scripts_and_decodes_entities() {
    let html = "<html><head><style>body{color:red}</style></head><body>\
                <script>alert('evil')</script><p>Hello &amp; &#x41;!</p><p>Next</p>\
                </body></html>";
    let text = html_to_text(html);
    assert!(!text.contains("alert"));
    assert!(!text.contains("color:red"));
    assert!(text.contains("Hello & A!"));
    assert!(text.contains("Next"));
    assert!(text.contains('\n'));
}
