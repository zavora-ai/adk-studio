## Install the Rust toolchain

ADK Studio projects compile to Rust programs built on the adk-rust framework, and the Studio binary itself is installed with cargo.

Install Rust with rustup:

```
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

On Windows, download and run `rustup-init.exe` from [rustup.rs](https://rustup.rs).

Then restart VS Code so it sees the new `PATH`, and choose **Check Setup**. This step completes when `rustc` is found on `PATH` or in `~/.cargo/bin`.
