use schemars::JsonSchema;
use scraper::{ElementRef, Html, Node, Selector};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use worker::{
    Context, Env, Fetch, Headers, Method, Request, RequestInit, Response, Result as WorkerResult,
};

const SERVER_NAME: &str = "medium-scraper-mcp";
const SERVER_VERSION: &str = "2.0.0";
const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Default, Clone, Serialize)]
struct ArticleMeta {
    title: String,
    author: String,
    publication: Option<String>,
    published: Option<String>,
    tags: Vec<String>,
    url: String,
    canonical: Option<String>,
    post_id: Option<String>,
    reading_time: Option<String>,
    excerpt: Option<String>,
    word_count: usize,
    paywalled: bool,
}

#[derive(Debug, Clone)]
struct Article {
    meta: ArticleMeta,
    body_markdown: String,
    via: String,
}

#[derive(Debug, Clone, Serialize)]
struct SearchHit {
    title: String,
    url: String,
    author: String,
    snippet: String,
}

#[derive(Debug, Clone, Serialize)]
struct WebResult {
    title: String,
    url: String,
    snippet: String,
    engine: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ReadPostArgs {
    /// Medium post URL. Accepts medium.com, *.medium.com, and Medium custom domains.
    url: String,
    /// Include image references in Markdown (default true).
    #[serde(default)]
    include_images: Option<bool>,
    /// Preserve code blocks (default true).
    #[serde(default)]
    include_code: Option<bool>,
    /// Attempt paywall bypass via proxy services (default false).
    #[serde(default)]
    bypass_paywall: Option<bool>,
    /// Preferred proxy service: freedium, readmedium, archive, auto (default auto).
    #[serde(default)]
    preferred_proxy: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ArticleInfoArgs {
    /// Medium article URL.
    url: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SearchMediumArgs {
    /// Search keywords.
    query: String,
    /// Optional Medium tag filter.
    #[serde(default)]
    tag: Option<String>,
    /// Maximum number of results (1-50, default 10).
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct FetchUrlsArgs {
    /// List of URLs to fetch (1-20).
    urls: Vec<String>,
    /// Output format: "markdown" (default) or "html".
    #[serde(default)]
    format: Option<String>,
    /// Truncate content to this length (default 200000).
    #[serde(default)]
    max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SearchWebArgs {
    /// Search query.
    query: String,
    /// Engine: auto, duckduckgo, bing, google (default auto).
    #[serde(default)]
    engine: Option<String>,
    /// Maximum number of results (1-100, default 10).
    #[serde(default)]
    max_results: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct UnifiedArgs {
    /// Operation to perform: search, convert, or info.
    operation: String,
    /// Medium URL (required for convert and info).
    #[serde(default)]
    url: Option<String>,
    /// Search query (required for search).
    #[serde(default)]
    query: Option<String>,
    /// Optional Medium tag filter (for search).
    #[serde(default)]
    tag: Option<String>,
    /// Maximum search results (1-50, default 10).
    #[serde(default)]
    limit: Option<usize>,
    /// Include image references in Markdown (default true).
    #[serde(default)]
    include_images: Option<bool>,
    /// Preserve code blocks (default true).
    #[serde(default)]
    include_code: Option<bool>,
    /// Attempt paywall bypass via proxy services (default false).
    #[serde(default)]
    bypass_paywall: Option<bool>,
    /// Preferred proxy service: freedium, readmedium, archive, auto.
    #[serde(default)]
    preferred_proxy: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ValidateSetupArgs {
    /// Optional Medium post URL to probe live.
    #[serde(default)]
    test_url: Option<String>,
}

fn env_var(env: &Env, name: &str) -> Option<String> {
    env.secret(name)
        .or_else(|_| env.var(name))
        .ok()
        .map(|v| v.to_string())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn is_medium_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if host == "medium.com" || host.ends_with(".medium.com") {
        return !parsed.path().starts_with("/tag/");
    }
    if parsed.path().starts_with("/p/") {
        return true;
    }
    slug_post_id(url).is_some()
}

fn slug_post_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let last = parsed.path_segments()?.next_back()?.to_string();
    if parsed.path().starts_with("/p/") {
        let id = last.trim();
        if id.len() == 8 || id.len() == 12 {
            return Some(id.to_string());
        }
    }
    let after_last_dash = last.rsplit('-').next()?;
    if after_last_dash.len() == 12 && after_last_dash.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(after_last_dash.to_string())
    } else {
        None
    }
}

async fn http_get(url: &str, cookies: Option<&str>) -> std::result::Result<(u16, String), String> {
    let headers = Headers::new();
    let _ = headers.set("User-Agent", USER_AGENT);
    let _ = headers.set(
        "Accept",
        "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
    );
    let _ = headers.set("Accept-Language", "en-US,en;q=0.9");
    if let Some(c) = cookies {
        if is_medium_url(url) {
            let _ = headers.set("Cookie", c);
        }
    }
    let mut init = RequestInit::new();
    init.with_method(Method::Get).with_headers(headers);
    let req = Request::new_with_init(url, &init).map_err(|e| format!("request init error: {e}"))?;
    let mut resp = Fetch::Request(req)
        .send()
        .await
        .map_err(|e| format!("fetch error for {url}: {e}"))?;
    let status = resp.status_code();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("response read error for {url}: {e}"))?;
    Ok((status, body))
}

fn select_meta(doc: &Html, selector: &str) -> Option<String> {
    let sel = Selector::parse(selector).ok()?;
    doc.select(&sel)
        .next()?
        .value()
        .attr("content")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn render_node_md(node: ElementRef, include_images: bool, include_code: bool, out: &mut String) {
    let tag = node.value().name();
    match tag {
        "script" | "style" | "noscript" | "nav" | "footer" | "aside" | "svg" | "button" => return,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let level = tag[1..].parse::<usize>().unwrap_or(2);
            let text = node.text().collect::<String>();
            let trimmed = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !trimmed.is_empty() {
                out.push_str(&format!("\n{} {}\n\n", "#".repeat(level), trimmed));
            }
            return;
        }
        "pre" => {
            if !include_code {
                return;
            }
            let code = node.text().collect::<String>();
            let trimmed = code.trim_matches('\n');
            if !trimmed.is_empty() {
                out.push_str("\n```\n");
                out.push_str(trimmed);
                out.push_str("\n```\n\n");
            }
            return;
        }
        "blockquote" => {
            let text = node.text().collect::<String>();
            let trimmed = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !trimmed.is_empty() {
                out.push_str(&format!("\n> {trimmed}\n\n"));
            }
            return;
        }
        "img" => {
            if include_images {
                if let Some(src) = node.value().attr("src").or_else(|| node.value().attr("data-src")) {
                    let alt = node.value().attr("alt").unwrap_or("");
                    out.push_str(&format!("\n![{alt}]({src})\n\n"));
                }
            }
            return;
        }
        "li" => {
            let text = node.text().collect::<String>();
            let trimmed = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !trimmed.is_empty() {
                out.push_str(&format!("- {trimmed}\n"));
            }
            return;
        }
        "p" => {
            let mut buf = String::new();
            for child in node.children() {
                match child.value() {
                    Node::Text(t) => buf.push_str(t),
                    Node::Element(_) => {
                        if let Some(el) = ElementRef::wrap(child) {
                            match el.value().name() {
                                "a" => {
                                    let txt = el.text().collect::<String>();
                                    let txt = txt.trim();
                                    if let Some(href) = el.value().attr("href") {
                                        if !txt.is_empty() {
                                            buf.push_str(&format!("[{txt}]({href})"));
                                        }
                                    } else {
                                        buf.push_str(txt);
                                    }
                                }
                                "code" => {
                                    if include_code {
                                        let txt = el.text().collect::<String>();
                                        buf.push_str(&format!("`{txt}`"));
                                    }
                                }
                                "strong" | "b" => {
                                    let txt = el.text().collect::<String>();
                                    if !txt.trim().is_empty() {
                                        buf.push_str(&format!("**{}**", txt.trim()));
                                    }
                                }
                                "em" | "i" => {
                                    let txt = el.text().collect::<String>();
                                    if !txt.trim().is_empty() {
                                        buf.push_str(&format!("*{}*", txt.trim()));
                                    }
                                }
                                "br" => buf.push('\n'),
                                _ => buf.push_str(&el.text().collect::<String>()),
                            }
                        }
                    }
                    _ => {}
                }
            }
            let cleaned = buf
                .lines()
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            if !cleaned.is_empty() {
                out.push_str(&cleaned);
                out.push_str("\n\n");
            }
            return;
        }
        _ => {}
    }
    for child in node.children() {
        if let Some(el) = ElementRef::wrap(child) {
            render_node_md(el, include_images, include_code, out);
        }
    }
}

fn parse_article(html: &str, url: &str, include_images: bool, include_code: bool) -> (ArticleMeta, String) {
    let doc = Html::parse_document(html);
    let title = select_meta(&doc, "meta[property='og:title']")
        .or_else(|| select_meta(&doc, "meta[name='title']"))
        .or_else(|| {
            Selector::parse("h1, title")
                .ok()
                .and_then(|s| doc.select(&s).next())
                .map(|el| el.text().collect::<String>().trim().to_string())
        })
        .unwrap_or_default();

    let author = select_meta(&doc, "meta[name='author']")
        .or_else(|| select_meta(&doc, "meta[property='article:author']"))
        .unwrap_or_default();

    let published = select_meta(&doc, "meta[property='article:published_time']")
        .or_else(|| select_meta(&doc, "meta[name='parsely-pub-date']"));
    let publication = select_meta(&doc, "meta[property='og:site_name']");
    let excerpt = select_meta(&doc, "meta[property='og:description']")
        .or_else(|| select_meta(&doc, "meta[name='description']"));
    let canonical = Selector::parse("link[rel='canonical']")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .and_then(|el| el.value().attr("href"))
        .map(|s| s.to_string());

    let mut tags = Vec::new();
    if let Ok(sel) = Selector::parse("a[href*='/tag/']") {
        for a in doc.select(&sel) {
            if let Some(href) = a.value().attr("href") {
                if let Some(tag) = href.split("/tag/").nth(1) {
                    let tag = tag.trim_matches('/').split('?').next().unwrap_or(tag);
                    if !tag.is_empty() && tag.len() < 40 && !tags.contains(&tag.to_string()) {
                        tags.push(tag.to_string());
                    }
                }
            }
        }
    }
    tags.truncate(8);

    let body_selectors = [
        "article",
        "div[data-testid='storyContainer']",
        "section[data-field='body']",
        "div[class*='postArticle-content']",
        ".article-content",
        ".post-content",
        "main",
        "body",
    ];
    let mut md = String::new();
    for sel_str in body_selectors {
        if let Ok(sel) = Selector::parse(sel_str) {
            if let Some(root) = doc.select(&sel).next() {
                render_node_md(root, include_images, include_code, &mut md);
                if md.split_whitespace().count() >= 25 {
                    break;
                }
                md.clear();
            }
        }
    }

    let word_count = md.split_whitespace().count();
    let lower = html.to_ascii_lowercase();
    let paywalled = lower.contains("member-only story")
        || lower.contains("create an account to read the full story")
        || lower.contains("paywall") && word_count < 250;

    let reading_time = if word_count > 0 {
        Some(format!("{} min read", (word_count / 200).max(1)))
    } else {
        None
    };

    let meta = ArticleMeta {
        title,
        author,
        publication,
        published,
        tags,
        url: url.to_string(),
        canonical,
        post_id: slug_post_id(url),
        reading_time,
        excerpt,
        word_count,
        paywalled,
    };
    (meta, md.trim().to_string())
}

fn with_frontmatter(article: &Article) -> String {
    let mut out = String::from("---\n");
    out.push_str(&format!("title: {:?}\n", article.meta.title));
    if !article.meta.author.is_empty() {
        out.push_str(&format!("author: {:?}\n", article.meta.author));
    }
    if let Some(pub_name) = &article.meta.publication {
        out.push_str(&format!("publication: {:?}\n", pub_name));
    }
    if let Some(published) = &article.meta.published {
        out.push_str(&format!("published: {:?}\n", published));
    }
    if !article.meta.tags.is_empty() {
        out.push_str(&format!("tags: {:?}\n", article.meta.tags));
    }
    if let Some(rt) = &article.meta.reading_time {
        out.push_str(&format!("reading_time: {:?}\n", rt));
    }
    out.push_str(&format!("url: {:?}\n", article.meta.url));
    out.push_str(&format!("via: {:?}\n", article.via));
    out.push_str("---\n\n");
    out.push_str(&article.body_markdown);
    out
}

async fn read_medium(
    url: &str,
    include_images: bool,
    include_code: bool,
    bypass_paywall: bool,
    preferred_proxy: &str,
    cookies: Option<&str>,
) -> std::result::Result<Article, String> {
    if !is_medium_url(url) {
        return Err(format!("not a recognized Medium URL: {url}"));
    }
    let (status, html) = http_get(url, cookies).await?;
    if status == 404 || status == 410 {
        return Err(format!("article not found (HTTP {status}): {url}"));
    }
    let (meta, body) = parse_article(&html, url, include_images, include_code);
    let words = meta.word_count;
    if !meta.paywalled && words >= 30 {
        return Ok(Article {
            meta,
            body_markdown: body,
            via: "direct".to_string(),
        });
    }

    if bypass_paywall {
        let proxies: Vec<&str> = match preferred_proxy {
            "freedium" => vec!["freedium"],
            "readmedium" => vec!["readmedium"],
            "archive" => vec!["archive"],
            _ => vec!["freedium", "readmedium", "archive"],
        };
        for proxy in proxies {
            let proxy_url = match proxy {
                "freedium" => format!("https://freedium.cfd/{url}"),
                "readmedium" => format!("https://readmedium.com/{url}"),
                "archive" => format!("https://archive.is/newest/{url}"),
                _ => continue,
            };
            if let Ok((pstatus, phtml)) = http_get(&proxy_url, None).await {
                if (200..400).contains(&pstatus) {
                    let (mut pmeta, pbody) = parse_article(&phtml, url, include_images, include_code);
                    if pmeta.word_count >= 200 {
                        if pmeta.title.is_empty() {
                            pmeta.title = meta.title.clone();
                        }
                        if pmeta.author.is_empty() {
                            pmeta.author = meta.author.clone();
                        }
                        pmeta.paywalled = false;
                        return Ok(Article {
                            meta: pmeta,
                            body_markdown: pbody,
                            via: proxy.to_string(),
                        });
                    }
                }
            }
        }
    }

    if words >= 30 {
        return Ok(Article {
            meta,
            body_markdown: body,
            via: "direct".to_string(),
        });
    }
    Err(format!(
        "could not extract article content from {url} (HTTP {status}); enable bypass_paywall for member-only posts"
    ))
}

fn urlencode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

async fn search_web_ddg(query: &str, limit: usize) -> Vec<WebResult> {
    let url = format!("https://html.duckduckgo.com/html/?q={}", urlencode(query));
    let Ok((status, html)) = http_get(&url, None).await else {
        return Vec::new();
    };
    if !(200..400).contains(&status) {
        return Vec::new();
    }
    let doc = Html::parse_document(&html);
    let mut results = Vec::new();
    let Ok(res_sel) = Selector::parse("div.result") else {
        return results;
    };
    let a_sel = Selector::parse("a.result__a").unwrap();
    let snip_sel = Selector::parse("a.result__snippet, div.result__snippet").unwrap();
    for el in doc.select(&res_sel) {
        let Some(a) = el.select(&a_sel).next() else {
            continue;
        };
        let title = a.text().collect::<String>().trim().to_string();
        let raw_href = a.value().attr("href").unwrap_or("").to_string();
        let href = if let Some(idx) = raw_href.find("uddg=") {
            let enc = &raw_href[idx + 5..];
            let enc = enc.split('&').next().unwrap_or(enc);
            url::form_urlencoded::parse(format!("u={enc}").as_bytes())
                .next()
                .map(|(_, v)| v.into_owned())
                .unwrap_or(raw_href)
        } else {
            raw_href
        };
        if href.is_empty() || title.is_empty() {
            continue;
        }
        let snippet = el
            .select(&snip_sel)
            .next()
            .map(|s| s.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        results.push(WebResult {
            title,
            url: href,
            snippet,
            engine: "duckduckgo".to_string(),
        });
        if results.len() >= limit {
            break;
        }
    }
    results
}

async fn search_web_bing(query: &str, limit: usize) -> Vec<WebResult> {
    let url = format!("https://www.bing.com/search?q={}", urlencode(query));
    let Ok((status, html)) = http_get(&url, None).await else {
        return Vec::new();
    };
    if !(200..400).contains(&status) {
        return Vec::new();
    }
    let doc = Html::parse_document(&html);
    let mut results = Vec::new();
    let Ok(li_sel) = Selector::parse("li.b_algo") else {
        return results;
    };
    let a_sel = Selector::parse("h2 a").unwrap();
    let p_sel = Selector::parse("p").unwrap();
    for el in doc.select(&li_sel) {
        let Some(a) = el.select(&a_sel).next() else {
            continue;
        };
        let title = a.text().collect::<String>().trim().to_string();
        let href = a.value().attr("href").unwrap_or("").to_string();
        if href.is_empty() || title.is_empty() {
            continue;
        }
        let snippet = el
            .select(&p_sel)
            .next()
            .map(|p| p.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        results.push(WebResult {
            title,
            url: href,
            snippet,
            engine: "bing".to_string(),
        });
        if results.len() >= limit {
            break;
        }
    }
    results
}

async fn search_medium_posts(query: &str, tag: Option<&str>, limit: usize) -> Vec<SearchHit> {
    let web_query = match tag {
        Some(t) if !t.trim().is_empty() => format!("site:medium.com {} {}", query, t.trim()),
        _ => format!("site:medium.com {}", query),
    };
    let mut results = search_web_ddg(&web_query, limit).await;
    if results.is_empty() {
        results = search_web_bing(&web_query, limit).await;
    }
    let mut seen = HashSet::new();
    results
        .into_iter()
        .filter(|r| seen.insert(r.url.clone()))
        .take(limit)
        .map(|r| {
            let author = url::Url::parse(&r.url)
                .ok()
                .and_then(|u| {
                    u.path_segments()
                        .and_then(|mut s| s.next().map(|seg| seg.to_string()))
                })
                .filter(|seg| seg.starts_with('@'))
                .unwrap_or_default();
            SearchHit {
                title: r.title,
                url: r.url,
                author,
                snippet: r.snippet,
            }
        })
        .collect()
}

fn schema_for<T: JsonSchema>() -> Value {
    let schema = schemars::schema_for!(T);
    let mut value = serde_json::to_value(schema).unwrap_or_else(|_| json!({"type": "object"}));
    if let Some(obj) = value.as_object_mut() {
        obj.remove("$schema");
    }
    value
}

fn tools_list() -> Value {
    json!([
        {
            "name": "read_medium_post",
            "description": "Read a Medium post by URL and return clean Markdown with frontmatter. Supports optional paywall bypass via freedium/readmedium/archive.",
            "inputSchema": schema_for::<ReadPostArgs>()
        },
        {
            "name": "get_article_info",
            "description": "Get Medium article metadata as JSON (title, author, publication, published date, tags, reading time, word count, canonical URL, post id, paywall status).",
            "inputSchema": schema_for::<ArticleInfoArgs>()
        },
        {
            "name": "search_medium",
            "description": "Search Medium articles by query and optional tag.",
            "inputSchema": schema_for::<SearchMediumArgs>()
        },
        {
            "name": "fetch_urls",
            "description": "Fetch and extract content from 1-20 URLs over pure HTTP (Markdown or HTML). Note: headless browser and yt-dlp fallbacks are unavailable on Cloudflare Workers.",
            "inputSchema": schema_for::<FetchUrlsArgs>()
        },
        {
            "name": "search_web",
            "description": "Search the web via DuckDuckGo or Bing HTML endpoints.",
            "inputSchema": schema_for::<SearchWebArgs>()
        },
        {
            "name": "medium_scraper",
            "description": "Unified compatibility tool for searching, converting, and getting Medium article info (operation=search|convert|info).",
            "inputSchema": schema_for::<UnifiedArgs>()
        },
        {
            "name": "validate_setup",
            "description": "Inspect Worker configuration and probe Medium/Freedium reachability.",
            "inputSchema": schema_for::<ValidateSetupArgs>()
        }
    ])
}

fn tool_ok_text(text: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

fn tool_ok_json(value: &Value) -> Value {
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string());
    tool_ok_text(text)
}

fn tool_err(message: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": message.into() }],
        "isError": true
    })
}

async fn call_tool(name: &str, args: Value, env: &Env) -> Value {
    let cookies = env_var(env, "MEDIUM_SCRAPER_COOKIES");
    let cookies_ref = cookies.as_deref();

    match name {
        "read_medium_post" => {
            let Ok(a) = serde_json::from_value::<ReadPostArgs>(args) else {
                return tool_err("invalid arguments for read_medium_post");
            };
            match read_medium(
                &a.url,
                a.include_images.unwrap_or(true),
                a.include_code.unwrap_or(true),
                a.bypass_paywall.unwrap_or(false),
                a.preferred_proxy.as_deref().unwrap_or("auto"),
                cookies_ref,
            )
            .await
            {
                Ok(article) => tool_ok_text(with_frontmatter(&article)),
                Err(e) => tool_err(e),
            }
        }
        "get_article_info" => {
            let Ok(a) = serde_json::from_value::<ArticleInfoArgs>(args) else {
                return tool_err("invalid arguments for get_article_info");
            };
            match read_medium(&a.url, false, false, false, "auto", cookies_ref).await {
                Ok(article) => tool_ok_json(&json!(article.meta)),
                Err(e) => tool_err(e),
            }
        }
        "search_medium" => {
            let Ok(a) = serde_json::from_value::<SearchMediumArgs>(args) else {
                return tool_err("invalid arguments for search_medium");
            };
            let limit = a.limit.unwrap_or(10).clamp(1, 50);
            let hits = search_medium_posts(&a.query, a.tag.as_deref(), limit).await;
            tool_ok_json(&json!(hits))
        }
        "fetch_urls" => {
            let Ok(a) = serde_json::from_value::<FetchUrlsArgs>(args) else {
                return tool_err("invalid arguments for fetch_urls");
            };
            if a.urls.is_empty() || a.urls.len() > 20 {
                return tool_err("urls must contain between 1 and 20 items");
            }
            let format = a.format.as_deref().unwrap_or("markdown");
            let max_chars = a.max_chars.unwrap_or(200_000);
            let mut results = Vec::with_capacity(a.urls.len());
            for u in a.urls {
                match http_get(&u, cookies_ref).await {
                    Ok((status, html)) => {
                        let (meta, md) = parse_article(&html, &u, true, true);
                        let mut content = if format == "html" { html } else { md };
                        if content.len() > max_chars {
                            content.truncate(max_chars);
                        }
                        results.push(json!({
                            "url": u,
                            "status": status,
                            "title": meta.title,
                            "content": content,
                            "format": format
                        }));
                    }
                    Err(e) => {
                        results.push(json!({ "url": u, "error": e }));
                    }
                }
            }
            tool_ok_json(&json!(results))
        }
        "search_web" => {
            let Ok(a) = serde_json::from_value::<SearchWebArgs>(args) else {
                return tool_err("invalid arguments for search_web");
            };
            let limit = a.max_results.unwrap_or(10).clamp(1, 100);
            let engine = a.engine.as_deref().unwrap_or("auto");
            let results = match engine {
                "bing" => search_web_bing(&a.query, limit).await,
                "duckduckgo" => search_web_ddg(&a.query, limit).await,
                _ => {
                    let ddg = search_web_ddg(&a.query, limit).await;
                    if ddg.is_empty() {
                        search_web_bing(&a.query, limit).await
                    } else {
                        ddg
                    }
                }
            };
            tool_ok_json(&json!({
                "query": a.query,
                "engine": engine,
                "results": results
            }))
        }
        "medium_scraper" => {
            let Ok(a) = serde_json::from_value::<UnifiedArgs>(args) else {
                return tool_err("invalid arguments for medium_scraper");
            };
            match a.operation.as_str() {
                "search" => {
                    let Some(q) = a.query else {
                        return tool_err("query is required for search operation");
                    };
                    let hits = search_medium_posts(&q, a.tag.as_deref(), a.limit.unwrap_or(10).clamp(1, 50)).await;
                    tool_ok_json(&json!(hits))
                }
                "convert" => {
                    let Some(u) = a.url else {
                        return tool_err("url is required for convert operation");
                    };
                    match read_medium(
                        &u,
                        a.include_images.unwrap_or(true),
                        a.include_code.unwrap_or(true),
                        a.bypass_paywall.unwrap_or(false),
                        a.preferred_proxy.as_deref().unwrap_or("auto"),
                        cookies_ref,
                    )
                    .await
                    {
                        Ok(article) => tool_ok_text(with_frontmatter(&article)),
                        Err(e) => tool_err(e),
                    }
                }
                "info" => {
                    let Some(u) = a.url else {
                        return tool_err("url is required for info operation");
                    };
                    match read_medium(&u, false, false, false, "auto", cookies_ref).await {
                        Ok(article) => tool_ok_json(&json!(article.meta)),
                        Err(e) => tool_err(e),
                    }
                }
                other => tool_err(format!("unknown operation: {other} (expected search, convert, or info)")),
            }
        }
        "validate_setup" => {
            let a = serde_json::from_value::<ValidateSetupArgs>(args).unwrap_or(ValidateSetupArgs { test_url: None });
            let medium_ok = http_get("https://medium.com/", None)
                .await
                .map(|(s, _)| s < 500)
                .unwrap_or(false);
            let freedium_ok = http_get("https://freedium.cfd/", None)
                .await
                .map(|(s, _)| s < 500)
                .unwrap_or(false);
            let mut report = json!({
                "version": SERVER_VERSION,
                "runtime": "cloudflare-workers",
                "medium_cookies_configured": cookies_ref.is_some(),
                "browser_fallback_available": false,
                "yt_dlp_available": false,
                "medium_reachable": medium_ok,
                "freedium_reachable": freedium_ok
            });
            if let Some(test_url) = a.test_url {
                match read_medium(&test_url, false, false, false, "auto", cookies_ref).await {
                    Ok(article) => {
                        report["test_url"] = json!(test_url);
                        report["test_word_count"] = json!(article.meta.word_count);
                        report["test_paywalled"] = json!(article.meta.paywalled);
                    }
                    Err(e) => {
                        report["test_url"] = json!(test_url);
                        report["test_error"] = json!(e);
                    }
                }
            }
            tool_ok_json(&report)
        }
        _ => tool_err(format!("unknown tool: {name}")),
    }
}

fn cors(mut resp: Response) -> WorkerResult<Response> {
    let h = resp.headers_mut();
    h.set("Access-Control-Allow-Origin", "*")?;
    h.set("Access-Control-Allow-Methods", "GET, POST, OPTIONS")?;
    h.set(
        "Access-Control-Allow-Headers",
        "Content-Type, Authorization, Mcp-Session-Id, MCP-Protocol-Version",
    )?;
    Ok(resp)
}

fn json_response(value: &Value, status: u16) -> WorkerResult<Response> {
    let resp = Response::from_json(value)?.with_status(status);
    cors(resp)
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

fn authorized(req: &Request, env: &Env) -> bool {
    let Some(expected) = env_var(env, "MCP_API_KEY") else {
        return true;
    };
    let Ok(Some(header)) = req.headers().get("Authorization") else {
        return false;
    };
    let Some(token) = header.strip_prefix("Bearer ") else {
        return false;
    };
    constant_time_eq(token.as_bytes(), expected.as_bytes())
}

async fn handle_one(payload: Value, env: &Env) -> Value {
    let id = payload.get("id").cloned().unwrap_or(Value::Null);
    let method = payload.get("method").and_then(Value::as_str).unwrap_or("");
    let params = payload.get("params").cloned().unwrap_or_else(|| json!({}));

    if method.starts_with("notifications/") {
        return Value::Null;
    }

    match method {
        "initialize" => {
            let protocol = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_PROTOCOL_VERSION);
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": protocol,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION },
                    "instructions": "Medium scraper and web fetch MCP tools running on Cloudflare Workers (pure HTTP; local disk download and headless Chromium/yt-dlp fallbacks require the CLI/native binary)."
                }
            })
        }
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tools_list() }
        }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let result = call_tool(name, args, env).await;
            json!({ "jsonrpc": "2.0", "id": id, "result": result })
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {method}") }
        }),
    }
}

#[worker::event(fetch)]
async fn main(mut req: Request, env: Env, _ctx: Context) -> WorkerResult<Response> {
    let path = req.path();
    if req.method() == Method::Options {
        return cors(Response::empty()?.with_status(204));
    }
    if path == "/health" {
        return json_response(
            &json!({
                "status": "ok",
                "service": SERVER_NAME,
                "version": SERVER_VERSION,
                "transport": "streamable-http",
                "runtime": "cloudflare-workers"
            }),
            200,
        );
    }
    if path != "/mcp" && !path.starts_with("/mcp/") {
        return cors(Response::error("Not found", 404)?);
    }
    if req.method() != Method::Post {
        return cors(Response::error("Use POST for Streamable HTTP MCP", 405)?);
    }
    if !authorized(&req, &env) {
        return cors(Response::error("Unauthorized", 401)?);
    }

    let payload: Value = match req.json().await {
        Ok(v) => v,
        Err(e) => {
            return json_response(
                &json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                }),
                400,
            );
        }
    };

    if let Some(batch) = payload.as_array() {
        let mut responses = Vec::with_capacity(batch.len());
        for item in batch {
            let r = handle_one(item.clone(), &env).await;
            if !r.is_null() {
                responses.push(r);
            }
        }
        return json_response(&Value::Array(responses), 200);
    }

    let response = handle_one(payload, &env).await;
    if response.is_null() {
        cors(Response::empty()?.with_status(202))
    } else {
        json_response(&response, 200)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_medium_urls() {
        assert!(is_medium_url("https://medium.com/@user/some-post-a1b2c3d4e5f6"));
        assert!(is_medium_url("https://blog.example.com/custom-domain-a1b2c3d4e5f6"));
        assert!(!is_medium_url("https://medium.com/tag/rust"));
    }

    #[test]
    fn constant_time_compare_works() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"secret", b"secret-longer"));
    }
}
