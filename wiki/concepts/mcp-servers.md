---
description: Give agents extra tools through the Model Context Protocol.
---

# MCP servers

MCP servers add tools to an agent. In **Settings → MCP servers**, Bridge can add, remove, turn on or off, re-key and test servers. A **Plugins** marketplace popup lists featured and full [MCP Registry](https://github.com/modelcontextprotocol/registry) entries. Choosing one prefills its endpoint or package and declared environment variables for you to review. Listings are not an endorsement or a security review, and OAuth, credentials and server-specific setup remain each publisher's requirements.

## Bridge Native

Bridge Native reads servers from `~/.bridge-native/mcp.toml`. The file is owner-only and unreadable from agent cells. Edits apply on next use.

```toml
[servers.files]                      # a local (stdio) server
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "/home/me/notes"]
trusted = true                       # its results don't count as untrusted content

[servers.vercel]                     # a remote (Streamable HTTP) server
url = "https://mcp.vercel.com"
auth = "oauth"                       # then: bridge mcp login vercel
```

* The prompt names each enabled server in one line. Tool definitions stay out of the prompt until a cell asks for them.
* A cell lists a server's tools with `mcp.tools(server)` and calls one with `use(server).tool_name({...})` or `mcp.call(server, tool, args)`.
* Connections start on first use and stay open.
* HTTP servers can use a bearer token (`headers`) or OAuth. `bridge mcp login NAME` opens a browser sign-in on this computer, and tokens refresh on their own.
* Tool calls are the `tool` effect, and `server.tool` targets can be used in `policy.toml`.
* Results from servers that are not `trusted` count as untrusted content, so later sends and tool calls in that conversation need your approval.

Command line: `bridge mcp list`, `bridge mcp tools NAME`, `bridge mcp login NAME`.

## Hermes

Hermes executes and owns its MCP configuration. Bridge's screen can add, test, enable, disable and remove servers (including optional bearer-token setup) through Hermes. MCP OAuth sign-in still happens in Hermes.

## Bridge as an MCP server

Bridge Native also exposes one MCP server of its own, [Agent Link](../platforms/agent-link.md). It only carries messages between you and a linked agent.
