# AGY ACP Adapter

Unofficial [Agent Client Protocol (ACP)](https://agentclientprotocol.com) adapter for the Google Antigravity CLI (`agy`).

The project started as a way to run Antigravity inside Zed, but the goal is broader: expose `agy` as a reusable ACP agent that can be consumed by any ACP-capable client.

> This project is unofficial and is not affiliated with Google, Antigravity, Zed Industries, or T3 Code.

## Status

Experimental, but usable.

Currently tested with **Zed on Windows**.

Planned next targets:

- ACP Registry distribution
- Zed registry installation
- T3 Code
- other ACP clients

## Why this exists

Antigravity provides the `agy` CLI, but does not currently expose a native ACP server.

This adapter runs as an ACP stdio server and translates ACP sessions and prompts into `agy` CLI executions while preserving Antigravity conversation state.

```text
ACP client
   |
   | JSON-RPC / ACP over stdio
   v
agy-acp
   |
   | agy CLI
   v
Antigravity
```

Zed is the first client used to develop and validate the adapter, but the adapter itself is intended to remain client-agnostic where possible.

## Features

- ACP stdio transport
- Antigravity conversation persistence and resume
- dynamic workspace handling through ACP `session/new` / `cwd`
- model selection exposed as an ACP config option
- Windows support
- configurable `agy` binary through `AGY_BIN`
- Zed/ACP `resource_link` support for referenced local files
- ACP image prompt support
- pasted images are decoded to temporary files and forwarded using Antigravity's `ADDITIONAL_METADATA` uploaded-image format
- session loading
- streaming responses

## Requirements

- Rust toolchain
- Antigravity CLI (`agy`) installed and authenticated
- an ACP-capable client

For the currently tested setup, Zed can be used as the ACP client.

## Build

```bash
cargo build --release
```

The binary is created at:

```text
target/release/agy-acp
```

On Windows:

```text
target\release\agy-acp.exe
```

## Zed setup

Until the adapter is available through the ACP Registry, configure it as a custom external agent in Zed.

Example for Windows:

```json
{
  "agent_servers": {
    "AGY": {
      "type": "custom",
      "command": "C:\\path\\to\\agy-zed-acp\\target\\release\\agy-acp.exe",
      "args": [],
      "env": {
        "HOME": "C:\\Users\\YOUR_USER",
        "USERPROFILE": "C:\\Users\\YOUR_USER",
        "AGY_BIN": "C:\\Users\\YOUR_USER\\AppData\\Local\\agy\\bin\\agy.exe"
      }
    }
  }
}
```

The adapter uses the workspace `cwd` supplied by the ACP client, so the executable does not need to live inside the project being edited.

## File references

ACP clients can send referenced files as `resource_link` prompt blocks.

For example, a client may send:

```json
{
  "type": "resource_link",
  "name": "RankingAchievementsView.tsx",
  "uri": "file:///C:/projects/app/src/RankingAchievementsView.tsx"
}
```

The adapter normalizes the local path and forwards enough context for `agy` to read the file from the active workspace.

## Image support

ACP image blocks contain Base64-encoded image data rather than a normal filesystem path:

```json
{
  "type": "image",
  "data": "<base64>",
  "mimeType": "image/png"
}
```

The adapter:

1. decodes the image;
2. writes it under the operating system temporary directory;
3. injects the temporary path using Antigravity's uploaded-image metadata format;
4. lets Antigravity load the image through its normal multimodal path.

Conceptually:

```text
clipboard / image picker
        |
        v
    ACP client
        |
        | image block (Base64)
        v
     agy-acp
        |
        | temporary image
        | + ADDITIONAL_METADATA
        v
       agy
```

Temporary images are stored under a directory similar to:

```text
%TEMP%\agy-acp\<session-id>\
```

## Permissions

Filesystem and command permissions are controlled by Antigravity, not by ACP itself.

If `agy` requires interactive approval while running through a non-interactive ACP client, configure Antigravity permissions appropriately.

`agy` also exposes:

```text
--dangerously-skip-permissions
```

Use that deliberately. It disables the permission barrier for the session rather than granting access to a single file or workspace.

## ACP client compatibility

### Zed

Zed is the current reference client for development and testing.

The adapter currently handles the parts of ACP needed for normal chat, session restore, model selection, workspace context, file references, and images.

### T3 Code

T3 Code already contains an ACP client/runtime. The intended direction is therefore to reuse this same adapter rather than build a separate Antigravity-specific protocol bridge for T3 Code.

Client-specific packaging or provider configuration may still be required.

## ACP Registry roadmap

The long-term installation path is the official ACP Registry so compatible clients can discover and install the agent without users manually configuring an executable path.

Before registry submission, this project still needs production-ready distribution and registry-specific compatibility work, including:

- versioned releases
- downloadable platform artifacts
- ACP authentication metadata required by the registry
- registry manifest and icon
- CI validation

## Known limitations

- The adapter implements the ACP surface needed by the current integration, not every optional ACP feature.
- Zed Skills are not automatically available to external ACP agents.
- Some Antigravity behavior used by the adapter is CLI/runtime behavior rather than a documented public integration API and may change between `agy` releases.
- Cross-platform support outside the tested Windows setup still needs validation.

## Development

```bash
cargo fmt --check
cargo check
cargo build --release
```

For ACP debugging in Zed, run:

```text
dev: open acp logs
```

## Origin

This project is derived from the original `agy-acp` adapter distributed in [`openabdev/openab`](https://github.com/openabdev/openab).

The standalone version adds and evolves support for Windows, dynamic ACP workspaces, file references, image forwarding, and broader ACP-client compatibility.

## License

MIT. See [LICENSE](LICENSE).
