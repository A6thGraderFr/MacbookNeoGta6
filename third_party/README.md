# Vendored crates

Microsoft's `windows-rs` crates, patched in through `[patch.crates-io]` in
the root `Cargo.toml` so that Mac-Loader's code builds as a macOS program (the
native build, with no Wine: `docs/native-macos.md`). On Windows each
compiles to the same code as the crates.io release it was copied from.
Licences: MIT or Apache-2.0, as upstream (the `license-*` files in each
folder).

| crate | version | change |
|---|---|---|
| `windows` | 0.62.2 | `#![cfg(windows)]` removed from `src/lib.rs`, so its bindings exist off Windows; pruned to the features Mac-Loader's crates enable: the rest of `src/Windows` deleted (about 4 MB left of 114). `[features]` is upstream's whole list, so a feature Mac-Loader newly enables builds only once its folder is copied back |
| `windows-core` | 0.62.2 | the items gated on `windows` (`BSTR`, `HSTRING` support, `Free`, the COM helpers Mac-Loader's bindings name) gated on `any(windows, unix)`; off Windows, `imp/marshaler.rs` answers `E_NOINTERFACE` (no marshaler) when `CoCreateFreeThreadedMarshaler` makes none, where upstream asserts. An `#[implement]` object asked for `IMarshal` goes there; the shim's stand-in makes no marshaler, so the assert would end the process |
| `windows-strings` | 0.5.1 | likewise for `PCSTR`, `PCWSTR`, `HSTRING`, `BSTR`; `HSTRING::to_os_string` and `From<&OsStr>` written for Unix (UTF-16 through `String`) |
| `windows-future` | 0.3.2 | `#![cfg(windows)]` added: `windows` always depends on it and it does not build for macOS; Mac-Loader uses none of it |

Off Windows, a `windows-sys` or `windows` import is a plain C symbol
(`windows-link`'s non-Windows `link!`), which `crates/mac-loader-win32` defines:
a thunk into mac-loader-native's function, a stand-in, or one written for macOS.

## Updating

When `windows` or `windows-core` moves to a new version in `Cargo.lock`:

1. Copy the new release from `~/.cargo/registry/src/*/` over the folder
   here.
2. Make the change in the table again (`grep -rn 'cfg(windows)'` finds the
   gates; widen the ones the build asks for).
3. For `windows`, delete the folders under `src/Windows` that no feature in
   Mac-Loader's `Cargo.toml` files needs (keep `[features]` as it is).
4. Check the build: `cargo check --target x86_64-apple-darwin -p mac-loader`
   (Mac-Loader is Mac only now; on Linux, `RUSTFLAGS="--cfg mac_loader_native" cargo check -p mac-loader`
   checks the same code).
