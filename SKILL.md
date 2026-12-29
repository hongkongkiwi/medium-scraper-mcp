---
name: medium-scraper-mcp
description: Read and search Medium posts (with paywall bypass and custom domains), batch-fetch web pages with headless-Chrome/yt-dlp fallback, and run multi-engine web search via CLI or MCP.
license: MIT
---

# Medium Scraper MCP (`medium-scraper-mcp`)

Rust CLI, Model Context Protocol (MCP) server (stdio and Streamable HTTP), and Cloudflare Worker for reading and searching Medium (including custom domains), converting posts to clean Markdown with paywall-aware fetching, batch web crawling with headless-Chrome and `yt-dlp` fallbacks, and multi-engine web search.

## Installation

```bash
cargo install --git https://github.com/hongkongkiwi/medium-scraper-mcp --locked
```

Or build from source:

```bash
git clone https://github.com/hongkongkiwi/medium-scraper-mcp
cd medium-scraper-mcp
cargo build --release
# Binary: ./target/release/medium-scraper-mcp
```

## Configuration & Environment Variables

| Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `MEDIUM_SCRAPER_COOKIES` | Optional | unset | Raw `Cookie` header (`sid=...; uid=...; cf_clearance=...`) to unlock member-only Medium posts directly. |
| `MEDIUM_SCRAPER_PROXY` | Optional | unset | Upstream HTTP/HTTPS/SOCKS5 proxy (`CRAWL4AI_MCP_PROXY` also accepted). |
| `MEDIUM_SCRAPER_HTTP_TOKEN` | Optional | unset | Bearer token required by `serve --transport http` when `--token` is omitted. |
| `MEDIUM_SCRAPER_TIMEOUT_MS` | Optional | `30000` | Per-request HTTP timeout in milliseconds. |
| `MEDIUM_SCRAPER_HEADLESS` | Optional | `true` | Run Chrome browser fallback headless. |
| `MEDIUM_SCRAPER_NO_BROWSER` | Optional | unset | Set `1` to disable headless-Chrome fallback. |
| `MEDIUM_SCRAPER_MAX_CONTENT_CHARS` | Optional | `200000` | Default truncation limit for `fetch_urls`. |
| `MEDIUM_SCRAPER_USER_AGENT` | Optional | rotation | Pin a fixed User-Agent instead of rotating. |
| `MEDIUM_SCRAPER_ACCEPT_LANGUAGE` | Optional | `en-US,en;q=0.9` | `Accept-Language` header. |
| `MEDIUM_SCRAPER_YTDLP_COOKIES_FROM_BROWSER` | Optional | unset | `yt-dlp` browser cookie source (e.g. `chrome`, `firefox:default`). |
| `MEDIUM_SCRAPER_YTDLP_COOKIEFILE` | Optional | unset | Netscape `cookies.txt` path for `yt-dlp`. |
| `OPENAI_BASE_URL` / `OPENAI_API_KEY` / `OPENAI_MODEL` | Optional | unset | OpenAI-compatible endpoint for optional `use_llm` cleanup in `fetch_urls`. |
| `MEDIUM_SCRAPER_VERBOSE` | Optional | unset | Set `1` for info-level stderr logging. |
| `MCP_API_KEY` | Worker only | unset | Optional Bearer token for Cloudflare Worker `/mcp` endpoint. |

## CLI Usage

Binary name: `medium-scraper-mcp`.

```bash
# List all MCP tools (or --json for full schemas)
medium-scraper-mcp tools
medium-scraper-mcp tools --json

# Call any MCP tool directly with JSON arguments
medium-scraper-mcp call read_medium_post --args '{"url":"https://medium.com/..."}'
medium-scraper-mcp call get_article_info --args '{"url":"https://medium.com/..."}'
medium-scraper-mcp call validate_setup --args '{}'

# Dedicated one-shot subcommands
medium-scraper-mcp fetch "https://example.com/article" --format markdown
medium-scraper-mcp search "rust async" --tag rust --limit 5
medium-scraper-mcp search-web "agent framework" --engine auto --max-results 5
medium-scraper-mcp doctor
```

## MCP Server Usage

### Stdio (default)

```bash
medium-scraper-mcp serve
```

Example MCP client config:

```json
{
  "mcpServers": {
    "medium-scraper": {
      "command": "medium-scraper-mcp",
      "args": ["serve"]
    }
  }
}
```

### Streamable HTTP

```bash
medium-scraper-mcp serve --transport http --host 127.0.0.1 --port 8080 --token "$MEDIUM_SCRAPER_HTTP_TOKEN"
```

MCP endpoint at `POST /mcp`, health check at `GET /healthz`.

```json
{
  "mcpServers": {
    "medium-scraper": {
      "type": "http",
      "url": "http://127.0.0.1:8080/mcp",
      "headers": {
        "Authorization": "Bearer <MEDIUM_SCRAPER_HTTP_TOKEN>"
      }
    }
  }
}
```

### Cloudflare Worker

`worker/` provides a pure-WASM Cloudflare Worker exposing the pure-HTTP MCP tools at `/mcp` and a health check at `/health` (local disk downloads and headless Chrome / `yt-dlp` fallbacks are omitted from the Worker):

```bash
cd worker && ./build.sh
npx wrangler secret put MCP_API_KEY
npx wrangler deploy
```

## Tools

| Tool | Available in CF Worker | Description |
| --- | --- | --- |
| `read_medium_post` | Yes | Read a Medium post by URL and return Markdown with frontmatter; optional paywall bypass via freedium/readmedium/archive. |
| `download_medium_post` | No (local disk) | Save a Medium post and images to `<output_dir>/Output/medium-scraper-mcp/<date>-<slug>.md`. |
| `get_article_info` | Yes | Return Medium article metadata JSON without body content. |
| `search_medium` | Yes | Search Medium articles by query and optional tag. |
| `fetch_urls` | Yes (pure HTTP) | Batch fetch 1–20 URLs as Markdown or HTML (native binary adds headless Chrome + `yt-dlp` + LLM cleanup). |
| `search_web` | Yes | Web search across 7 engines with automatic fallback (`auto`, `google`, `bing`, `duckduckgo`, `baidu`, `sogou`, `so360`, `yandex`). |
| `medium_scraper` | Yes | Compatibility unified tool (`operation=search\|convert\|info`). |
| `validate_setup` | Yes | Report dependency, proxy, cookie, and connectivity status (with optional `test_url`). |
