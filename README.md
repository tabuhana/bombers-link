# Link

Give it a GitHub repo, and it becomes an app that opens in Bombers. Windows only.

It works for web projects that become a page, for Node programs that have a page of their own, for Omarchy themes, and for
projects whose maker puts a finished Windows program beside the code, under Releases.

You type it as `bottle`:

```
bottle look <link>      say what a repo is and what it needs. Nothing in it is run, and nothing is kept
bottle check <link>     the same, and look for anything harmful in it
bottle add <link>       check it, get what it needs, ask you, and then build it in a closed box
bottle list             the apps that were added
bottle open <app>       open one
bottle update <app>     get its newest version, with the same checks and the same question
bottle remove <app>     remove one. It asks what to do with what the app saved
```

Nothing from a repo runs before you say yes. Link tells you what it found. It can't promise that a program is safe.

An app is built in a closed box without internet, and opens in a closed window. It saves a file to your PC only where you
say so. A finished program isn't built. It runs in the same closed box, and opens its own window.

To build it you need Rust. `cargo build --release` makes `bottle.exe` in `target/release`.
