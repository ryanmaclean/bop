# Third-party notices

bop itself is MIT licensed (see `LICENSE`). The release packages for macOS
also contain the following third-party components.

## zellij

A pre-built, unmodified `zellij` binary (pinned release, SHA-256 verified by
`scripts/package-macos.nu`) is bundled. Source: https://github.com/zellij-org/zellij

    MIT License

    Copyright (c) 2020 Zellij contributors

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

## Noto Sans Symbols 2

The BopDeck Quick Look extension embeds the Noto Sans Symbols 2 font so card
glyphs render. It is licensed under the SIL Open Font License 1.1. The licence
text ships in the package as `NotoSansSymbols2-OFL.txt` and in the repository
at `macos/bop/Fonts/OFL.txt`.

## Rust crates

The `bop` binary statically links Rust crates. Their names, versions and licence
expressions are listed in `THIRD_PARTY_CRATES.txt` in each package (generated
with `cargo tree`). Every dependency licence must be on the allow list in
`deny.toml`; check it with `cargo deny check licenses`.
