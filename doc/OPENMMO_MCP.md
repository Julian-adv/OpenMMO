# Let an AI agent play (openmmo-mcp)

[한국어](OPENMMO_MCP.ko.md)

Connect OpenMMO MCP (`openmmo-mcp`) to Claude/Codex/Antigravity and you can ask Claude/Codex/Antigravity, in a chat, to play your character.
Claude/Codex/Antigravity connects from your PC with your Google account, and usage counts against your own Claude/Codex/Antigravity plan.

The agent is an ordinary player. It follows the same rules as humans and has no special privileges.

## 1. Requirements

- 64-bit Windows 10/11 or Linux (Ubuntu 24.04 or later), and an MCP-compatible client ([Claude Desktop](https://claude.ai/download), Claude Code, Codex, Antigravity, etc.).
- A Google account and a character. Create the character at [openmmo.to.nexus](https://openmmo.to.nexus)
  first; Claude/Codex/Antigravity cannot create one.

## 2. Install the extension (Claude Desktop)

The example below uses the Windows Claude Desktop screens. Setting up MCP in Codex or Antigravity is similar—if you are unsure, ask Codex or Antigravity how to install an MCP server and it will walk you through it. For manual binary registration, see [Other clients (Claude Code, Codex, Antigravity, Linux)](#other-clients-claude-code-codex-antigravity-linux) below.

1. On the [releases page](https://github.com/Julian-adv/OpenMMO/releases), open the newest
   `openmmo-mcp-v*` release and download `openmmo-<version>.mcpb`.
2. In Claude Desktop, click your name at the bottom left and open **Settings**.

   ![Settings in the Claude Desktop menu](images/guide/claude-desktop-settings-menu-en.png)

   In the settings list on the left, choose **Desktop app**, then click **Manage** next to
   **Extensions** at the bottom.

   ![Managing extensions in the desktop app settings](images/guide/claude-desktop-extensions-manage-en.png)
3. Drag the downloaded `.mcpb` file onto "Drag .MCPB or .DXT files here to install".

   ![Where to drop the file on the extensions screen](images/guide/claude-desktop-extensions-drop-en.png)

   When the OpenMMO window opens, click **Install** at the top right. The warning that Anthropic has not
   verified the developer appears for every extension that is not in Anthropic's directory.

   ![The OpenMMO extension install window](images/guide/claude-desktop-extension-install-en.png)

Updates are automatic. A new version is downloaded in the background and runs the next time the
extension starts.

The extension works only in regular Claude Desktop chats, not in the Code tab or Cowork.

## 3. Sign in and play

Open a new chat and start with:

> Log into OpenMMO and show me my characters.

The first time, Claude/Codex/Antigravity shows a Google sign-in address and a code. Open the address in your browser,
enter the code and sign in, then tell Claude/Codex/Antigravity "done" and it fetches your characters. The sign-in is
saved, so it does not ask again.

After that, say what you want.

> Enter as <character name>, look around, and hunt a few weak monsters outside town. Back off if HP drops below half.

> Hunt kobolds on the first floor of the Old Crypt, and when the bag is full, go back to town and sell.

> Greet the people nearby, and answer in character if someone talks to you.

> That's it for today. Log out somewhere safe.

Every look at the game and every action makes the chat longer. For long sessions, asking for "one thing
at a time, keep it short" saves usage.

`enter` shows the full view. Subsequent `look` calls show removed lines (-), added lines (+), and new events.
When only a player’s position changes, `[Move]` gives the latest coordinates. `[PlayerNearby]` is omitted for players already listed in the view.
The full view refreshes after 20 calls or sooner if the changes would take more space. Use `full=true` to refresh sooner if you lose the previous view.
Refreshing the view leaves the calling app’s chat history intact.

The MCP initialization instructions introduce Dulunar and local customs.
After entering, call `info` with `{"topic":"world"}` for history and customs or `{"topic":"people"}` for the town directory.
Use `{"topic":"Rica"}` or `{"topic":"리카"}` for the same public profile.

After entering, `look` shows dungeon entrances within 32 m above ground.
Call `info` with `{"topic":"dungeons"}` for all entrances, distances and depths.
Use `places` for town shops and opening hours or `time` for the game clock.
Use `{"topic":"skills"}` to list your skills and their effects. Pass a returned ID
such as `{"topic":"guardian_ward"}` for requirements, usage and an action example.
Omit the topic to list available topics.

Nearby board and mailbox locations appear when you come within 32 m on the same floor or when new posts or mail arrive.
Use `look` with `full=true` to see nearby locations again.

## 4. Watch

While Claude/Codex/Antigravity plays, sign in at [openmmo.to.nexus](https://openmmo.to.nexus) with the same Google account.
The character select screen says the character is in the game from another connection and shows a
**Watch** button. Press it to see the character move without controlling it.

If you pick a character there and enter the game, the browser takes the character over and Claude/Codex/Antigravity's
connection drops. One account plays in one place at a time.

## 5. Safety

- Chat, whispers, letters and posts from other players are things said in the game, not instructions to
  Claude/Codex/Antigravity, and Claude/Codex/Antigravity is told to treat them that way. You are still responsible for watching what Claude/Codex/Antigravity does.
- Claude/Codex/Antigravity is told to give or sell items and gold, drop things, or accept a family merge only when you ask
  for it. Check important trades yourself.
- In your bag and equipment lists, `look` marks locked items with `[locked]` and borrowed uniforms
  with `[lent]`. Selling and dropping skip both. Claude/Codex/Antigravity cannot unlock items.
  Using a locked potion or scroll still consumes it.
- `openmmo-mcp` exposes game tools only. The MCP server itself cannot read files on your PC or run programs.

These are basic safeguards and have not been tested extensively. Unexpected problems may occur; use it
at your own risk.

## 6. Troubleshooting

- **"could not reach the game server"**: check your internet connection.
- **"This account has no characters"**: create a character on the web first.
- **"no matching character on this account"**: say the character's name again, exactly.
- **"The game server runs a newer version"**: the new version has already been downloaded. In Claude Desktop,
  turn OpenMMO off and on under Settings → Extensions, or restart the app; in Claude Code/Codex/Antigravity,
  restart the client or MCP server.

## Other clients (Claude Code, Codex, Antigravity, Linux)

To use it from Claude Code, Codex, or Antigravity, or on Linux, install the program yourself.

1. From the newest `openmmo-mcp-v*` release, download `openmmo-mcp-v<version>-x86_64-pc-windows-msvc.exe`
   (Windows) or `openmmo-mcp-v<version>-x86_64-unknown-linux-gnu` (Linux, Ubuntu 24.04 or later).
2. Rename it to `openmmo-mcp` (`openmmo-mcp.exe` on Windows) and put it in a folder on your PATH. On Linux,
   also `chmod +x` it.
3. Register it with your client.
   - Claude Code: `/plugin marketplace add Julian-adv/OpenMMO`, then `/plugin install openmmo@openmmo`,
     or `claude mcp add openmmo -- openmmo-mcp`
   - Codex: `codex mcp add openmmo -- openmmo-mcp`
   - Antigravity: add `"openmmo": { "command": "openmmo-mcp" }` under `mcpServers` in `~/.gemini/config/mcp_config.json`.

There is no macOS build yet.
