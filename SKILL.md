---
name: medium-scraper-mcp
description: Read, search, and convert Medium posts to Markdown with paywall-aware fetching, multi-engine web search, and batch URL extraction from one Rust CLI, MCP server, and Cloudflare Worker.
license: MIT
---

# Medium Scraper MCP

`medium-scraper-mcp` reads Medium articles (including custom domains), extracts metadata, searches Medium and the web, and converts web pages to clean Markdown.

## Installation

```bash
cargo install --git https://github.com/hongkongkiwi/medium-scraper-mcp
```

Or build from source:

```bash
cargo build --release
```

## CLI

```bash
# Fetch a single URL as Markdown (one-shot)
medium-scraper-mcp fetch "https://example.com/article" --format markdown

# Search Medium posts
medium-scraper-mcp search "rust async" --tag rust --limit 5

# Search across web engines
medium-scraper-mcp search-web "agent framework" --engine auto --max-results 5

# Check environment, cookies, Chrome, and yt-dlp availability
medium-scraper-mcp doctor
```

## MCP Server

```bash
# Stdio MCP (default — for Claude Desktop, Codex, Cursor, Gemini CLI)
medium-scraper-mcp serve

# Streamable HTTP MCP at /mcp
medium-scraper-mcp serve --transport http --host 127.0.0.1 --port 8080
```

Example MCP client config:

```json
{
  "mcpServers": {
    "medium-scraper": {
      "command": "/path/to/medium-scraper-mcp"
    }
  }
}
```

### Tools

| Tool | Description | Available in CF Worker |
| --- | --- | --- |
| `read_medium_post` | Read a Medium post by URL and return Markdown with frontmatter; optional `bypass_paywall` via freedium/readmedium/archive | Yes |
| `download_medium_post` | Save a Medium post and images to local disk (`output/medium-scraper-mcp/<date>-<slug>.md`) | No (local disk) |
| `get_article_info` | Return Medium article metadata JSON without body content | Yes |
| `search_medium` | Search Medium articles by query and optional tag | Yes |
| `fetch_urls` | Batch fetch 1-20 URLs as Markdown or HTML (native binary adds Chromium + yt-dlp + LLM cleanup) | Yes (pure HTTP) |
| `search_web` | Web search with automatic fallback across search engines | Yes (DuckDuckGo/Bing) |
| `medium_scraper` | Compatibility tool with `operation=search\|convert\|info` | Yes |
| `validate_setup` | Inspect configuration and probe Medium/Freedium reachability | Yes |

## Environment Variables

- `MEDIUM_SCRAPER_COOKIES`: Raw Cookie header (`sid`/`uid`) for member-only Medium posts.
- `MEDIUM_SCRAPER_HTTP_TOKEN`: Bearer token for native `--transport http`.
- `MCP_API_KEY`: Optional Bearer token for the Cloudflare Worker `/mcp` endpoint.
- `MEDIUM_SCRAPER_PROXY`: Upstream HTTP/SOCKS5 proxy (native binary).
- `OPENAI_BASE_URL`, `OPENAI_API_KEY`, `OPENAI_MODEL`: Optional LLM cleanup in `fetch_urls` (native binary).

## Cloudflare Worker

The `worker/` directory contains a pure Rust WASM Cloudflare Worker (`worker = "0.9"`) exposing the pure-HTTP MCP tools at `/mcp` and a health check at `/health`. Local disk downloads (`download_medium_post`) and headless Chromium / `yt-dlp` fallbacks are intentionally omitted from the Worker.

```bash
cd worker
./build.sh
wrangler deploy
```
