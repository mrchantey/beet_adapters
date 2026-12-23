# beet_adapters_discord

Discord as a beet server: each message and slash command the bot is addressed by is a request to the router beneath a `<DiscordServer>`, its response sent back into Discord.

## Examples

Each is a scene, run from the repository root with `just cli --entry=crates/discord/examples/<name>.bsx`:

| example | what it shows |
| --- | --- |
| `command_demo.bsx` | routes as slash commands and `!` commands, their params the options |
| `chatbot.bsx` | a conversation per channel, each message a turn of a thread whose model the scene authors |
| `chatbot_deploy.bsx` | the chat bot deployed to Lightsail, its token and key the stack's secrets |
| `http_api.bsx` | the rest api as cli commands, no gateway |

## Setup

1. Create an application at <https://discord.com/developers/applications>, then under Bot reset its token and enable the Message Content intent.
2. Invite it with the `bot` and `applications.commands` scopes.
3. Set `DISCORD_TOKEN`, and for the chat bot `OPENAI_API_KEY`, in the environment or the entry's secrets document, `crates/discord/examples/secrets.toml`.
