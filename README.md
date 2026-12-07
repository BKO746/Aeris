# Aeris (`.ae`)

Aeris is a scripting and systems automation language implemented in Rust and evaluated via `aeris-eval`. It pairs expressive language constructs (`let`/`var`, `fn`, `struct`, `enum`, `match`, loops, and ranges) with built-in modules for file I/O, environment variables, JSON, HTTP/HTTPS (`ureq`), and raw TCP sockets.

## Installation

### Prerequisites
* **Rust toolchain** (`rustc` and `cargo`)
* **Git**

### Build and Install from Source
Clone the repository and install the CLI binary from the workspace:

```bash
git clone [https://github.com/BKO746/aeris.git](https://github.com/BKO746/aeris.git)
cd aeris
cargo install --path crates/aeris-cli --force
