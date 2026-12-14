# kkode Host and the desktop

On macOS and Linux, the desktop auto-starts a private kkode Host on its first workspace operation. The daemon uses same-user Unix sockets under `~/.kkode/host` and opens no network listener.

On its first connection, each desktop process asks the running host for its build. A host from a different build (after a reinstall or a rebuild) is asked to exit, and this build starts a fresh one. Any agent turns still running in the old host stop.

The host owns ACP child processes, PTYs, and normal editor file and Git operations. The desktop renders conversation and terminal events, owns its window and editor buffers, and answers requests that need its clipboard or native tools.

Desktop-started agent turns can finish after the desktop disconnects. Nobody is left to answer the agent's questions then, so the host turns down permission requests and fails other requests that need the desktop. A conversation whose turn is still finishing can't be reopened until it ends. Provider sessions reopen through ACP when available. Interactive terminal tabs with saved IDs can reattach to their existing shell.

Windows retains the existing in-process implementation. The older standalone PTY host's running shells belong to that older process and cannot be transferred into the new daemon.
