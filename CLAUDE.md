# wtmp

Pure Rust. Don't add dependencies that link or compile C libraries (no SQLite, libsystemd, PAM).
This began as a fork of wtmpdb; upstream is only a reference and is never merged.

Never write to the login database file. Only wtmpdbd may, and tests must not contact the real one.

## Commits

End commit messages in this repo with:

    Signed-off-by: Arun <carun@protonmail.com>
    Co-Authored-By: Claude Code <noreply@anthropic.com>
