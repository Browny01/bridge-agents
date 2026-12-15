# Agent platform logos

The Connections settings page shows these marks next to each agent platform
(`apps/bridge/src/components/platformLogos.ts`). Every file is an official mark, bundled
locally and never fetched at runtime. Files are unmodified copies of their source (collected
2026-12-14), except `a2a.svg` (see its row).

All logos are trademarks of their owners. Bridge uses them only to identify the platform a
connection goes to; it implies no endorsement. Simple Icons files are CC0-1.0 (the marks
themselves remain trademarks). LobeHub Icons (`@lobehub/icons-static-svg`) is MIT-licensed
(notice below); it is used only where an official vector was not available as a plain SVG,
and each such file was checked against the official artwork named below. The A2A and goose
files come from Apache-2.0 repositories (license and notices below).

| Platform row                | File                 | Source                                                                                                                                      | Source type                                      | License / notes                                                                                                                                                                                                                                                                                                                                                                            |
| --------------------------- | -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Bridge Native               | `../bridge-icon.png` | Bridge's own app icon (already in the repo)                                                                                                 | Own asset                                        | Bridge.                                                                                                                                                                                                                                                                                                                                                                                    |
| Hermes Agent, Local Hermes  | `hermes-agent.svg`   | `@lobehub/icons-static-svg@1.107.0` `icons/hermesagent.svg`                                                                                 | LobeHub (secondary)                              | MIT (file). Matches the official mono app icon in github.com/NousResearch/hermes-agent (`apps/desktop/assets/icon.icon/Assets/mono.png`, `apps/docs/public/img/favicon.svg`), which ships only as PNG or a white app tile.                                                                                                                                                                 |
| OpenClaw                    | `openclaw.svg`       | `@lobehub/icons-static-svg@1.107.0` `icons/openclaw-color.svg`                                                                              | LobeHub (secondary)                              | MIT (file). Static copy of the lobster in github.com/openclaw/openclaw `ui/public/favicon.svg`; the official file is animated (SMIL), which would move in a settings list.                                                                                                                                                                                                                 |
| Ollama                      | `ollama.svg`         | `simple-icons@16.41.0` `icons/ollama.svg` (Simple Icons source: github.com/ollama/ollama/issues/2152)                                       | Simple Icons                                     | CC0-1.0.                                                                                                                                                                                                                                                                                                                                                                                   |
| LM Studio                   | `lmstudio.svg`       | `simple-icons@16.41.0` `icons/lmstudio.svg` (Simple Icons source: files.lmstudio.ai/lmstudio_icon2.svg)                                     | Simple Icons                                     | CC0-1.0.                                                                                                                                                                                                                                                                                                                                                                                   |
| A2A agent                   | `a2a.svg`            | github.com/a2aproject/A2A `docs/assets/a2a_logo/icon/black/SVG/a2a_icon_black.svg`                                                          | Official repo                                    | Apache-2.0 (see below). The Agent2Agent protocol's own icon (Linux Foundation project). Shown because the row is "any agent that speaks A2A", not a specific vendor. **Modified:** the two Adobe Illustrator `<metadata>` blocks (Save-for-Web slices and an XMP packet holding a JPEG thumbnail) were removed; the artwork (paths and polygons) is unchanged and renders pixel-identical. |
| Muse Code                   | `muse-code.svg`      | meta-models.github.io/muse-code-sdk/next/favicon.svg                                                                                        | Official docs site (Meta's `meta-models` GitHub) | Meta trademark. The icon of Muse Code's official SDK docs; no separate Muse Code brand mark was found.                                                                                                                                                                                                                                                                                     |
| Grok (xAI API), Grok Bot    | `grok.svg`           | `@lobehub/icons-static-svg@1.107.0` `icons/grok.svg`                                                                                        | LobeHub (secondary)                              | MIT (file). Same mark as grok.com/images/favicon.svg, the icon of both docs.grok.com (the xAI API docs this row links to) and grok.com/grok-bot. The official file is the mark on a blurred app tile, so the plain mark is used.                                                                                                                                                           |
| Muse Spark (Meta Model API) | `meta.svg`           | `simple-icons@16.41.0` `icons/meta.svg` (guidelines: facebook.com/brand/resources/meta/company-brand)                                       | Simple Icons                                     | CC0-1.0. dev.meta.ai, where Model API keys are made, uses the Meta logo. Painted in Simple Icons' official hex `#0467DF`.                                                                                                                                                                                                                                                                  |
| OpenAI Dots                 | `openai.svg`         | OpenAI brand package cdn.openai.com/brand/openai-logos.zip, `OpenAI-logos/SVGs/OAI_OpenAI-Blossom_Black.svg` (zip sha256 `c54e85ab…3222db`) | Official brand page (openai.com/brand)           | OpenAI trademark, used as provided per OpenAI's brand guidelines. Dots is an OpenAI product inside ChatGPT with mascots but no standalone logo; the row is named after OpenAI, so the vendor mark is accurate.                                                                                                                                                                             |
| Muse (Meta AI app)          | `muse.svg`           | muse.ai/images/landing/brand/muse-logo.svg                                                                                                  | Official product site                            | Meta trademark. Meta's Muse personal agent ("Muse — Your Personal AI Agent from Meta").                                                                                                                                                                                                                                                                                                    |
| OpenCode                    | `opencode.svg`       | `simple-icons@16.41.0` `icons/opencode.svg` (Simple Icons source: github.com/anomalyco/opencode `packages/identity/mark.svg`)               | Simple Icons                                     | CC0-1.0.                                                                                                                                                                                                                                                                                                                                                                                   |
| Letta                       | `letta.svg`          | docs.letta.com/favicon.svg                                                                                                                  | Official docs site                               | Letta trademark. Same mark as the Letta wordmark on docs.letta.com.                                                                                                                                                                                                                                                                                                                        |
| ACP row: Claude Code        | `claude-code.svg`    | `simple-icons@16.41.0` `icons/claudecode.svg` (Simple Icons source: code.claude.com)                                                        | Simple Icons                                     | CC0-1.0. Painted in Simple Icons' official hex `#D97757`.                                                                                                                                                                                                                                                                                                                                  |
| ACP row: Codex              | `codex.svg`          | `@lobehub/icons-static-svg@1.107.0` `icons/codex-color.svg`                                                                                 | LobeHub (secondary)                              | MIT (file). OpenAI Codex app mark. Verified during PR review against the app icon inside OpenAI's official Codex macOS app archive, persistent.oaistatic.com/codex-app-prod/Codex-darwin-arm64-26.623.141536.zip (openai.com/codex and the openai/codex repo only carry the OpenAI logo).                                                                                                  |
| ACP row: Gemini CLI         | `gemini-cli.svg`     | `@lobehub/icons-static-svg@1.107.0` `icons/geminicli-color.svg`                                                                             | LobeHub (secondary)                              | MIT (file). Matches the official icon in github.com/google-gemini/gemini-cli `packages/vscode-ide-companion/assets/icon.png` and geminicli.com/icon.png (both PNG only).                                                                                                                                                                                                                   |
| ACP row: goose              | `goose.svg`          | github.com/block/goose `documentation/static/img/goose.svg`                                                                                 | Official repo                                    | Apache-2.0 (see below), Copyright 2024 Block, Inc. goose is a Block trademark.                                                                                                                                                                                                                                                                                                             |

## Model providers

Settings → Providers, Settings → Usage and every model picker show the provider's mark
(`providerMark` in `platformLogos.ts`). They reuse the files above where the product is the
same (Codex `codex.svg`, Claude Code `claude-code.svg`, Grok Build `grok.svg`, OpenCode
`opencode.svg`, OpenAI `openai.svg`) and add these three, collected 2026-12-15, unmodified:

| Provider   | File             | Source                                                                                | Source type         | License / notes                                                                                                                                          |
| ---------- | ---------------- | ------------------------------------------------------------------------------------- | ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| OpenRouter | `openrouter.svg` | `simple-icons@16.41.0` `icons/openrouter.svg` (Simple Icons source: openrouter.ai)    | Simple Icons        | CC0-1.0. OpenRouter trademark.                                                                                                                           |
| Anthropic  | `anthropic.svg`  | `simple-icons@16.41.0` `icons/anthropic.svg` (Simple Icons source: www.anthropic.com) | Simple Icons        | CC0-1.0. Anthropic trademark; shown for the Anthropic API provider (Claude Code keeps its own mark).                                                     |
| xAI        | `xai.svg`        | `@lobehub/icons-static-svg@1.107.0` `icons/xai.svg`                                   | LobeHub (secondary) | MIT (file, notice below). The xAI company mark, as on x.ai; used for the xAI API provider. Grok Build, a Grok product, keeps the Grok mark (`grok.svg`). |

Provider ids with no mark (custom `runtime.toml` providers, the test `mock` provider) show a
neutral lucide `Cpu` icon. Hermes' Google and Nous providers keep the raster icons in
`../providers/`.

## Platforms that keep a neutral icon

| Platform row          | Icon           | Why                                                                                                                                                   |
| --------------------- | -------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| OpenAI-compatible API | lucide `Cloud` | A category of servers (vLLM, LiteLLM, Open WebUI, OpenRouter…), not one product. The OpenAI logo would wrongly suggest the connection goes to OpenAI. |

Saved connections whose platform is unknown keep the lucide `Radio` icon.

## Display

- One-colour marks (`mono` in `platformLogos.ts`) are painted as a CSS mask in the text
  colour, so black marks stay visible in dark mode; Meta and Claude Code use their official
  brand colour instead.
- Colour marks sit on the neutral row tile unchanged.
- App icons with their own background (Bridge Native, Muse Code) fill the tile.
- `openai.svg` is displayed at 1.8× (CSS `scale`) because the official file's blossom fills
  only about half of its 716-unit canvas; the file is unchanged.

## License notices

### LobeHub Icons (MIT)

Applies to `hermes-agent.svg`, `openclaw.svg`, `grok.svg`, `codex.svg`, `gemini-cli.svg` and `xai.svg`,
from `@lobehub/icons-static-svg` (https://github.com/lobehub/lobe-icons). The marks
themselves remain trademarks of their owners; the license covers LobeHub's files.

```text
MIT License

Copyright (c) 2023 LobeHub

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Apache License 2.0 (A2A, goose)

`a2a.svg` comes from https://github.com/a2aproject/A2A and `goose.svg` from
https://github.com/block/goose; both repositories are licensed under the Apache License,
Version 2.0. A copy of the license is in `LICENSE-Apache-2.0.txt` next to this file (also at
https://www.apache.org/licenses/LICENSE-2.0). Neither repository has a NOTICE file.

- goose: Copyright 2024 Block, Inc. Unmodified.
- A2A: copyright the A2A project authors. Modified by Bridge as described in the `a2a.svg`
  row above (metadata removed, artwork unchanged).

The Apache License grants no trademark rights; the A2A and goose names and marks belong to
their owners and are used only to identify those platforms.
