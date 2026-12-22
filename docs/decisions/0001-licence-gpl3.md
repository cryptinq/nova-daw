# 0001 — Nova is GPL-3.0-or-later

Date: 2026-12-22. Decided by the owner.

- Nova is distributed free of charge as open source under GPL-3.0-or-later (`LICENSE`).
- ASIO (GPLv3 option of the Steinberg SDK) is therefore compatible: the `asio` feature may ship in Windows builds.
- VST2: Steinberg no longer grants licences, independently of Nova's licence. The `vst2` feature stays off in every distributed binary; it remains available for local builds.
- Third-party crates keep the permissive allow-list of `deny.toml`; workspace crates are ignored by `cargo deny` as private.
- Name: the code name "Trame" is replaced by "Nova" (`nova-*` crates, `.nova` projects).
