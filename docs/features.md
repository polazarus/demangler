# Features

Optional exhaustive feature combinations can be checked with the third-party
[`cargo-all-features`](https://crates.io/crates/cargo-all-features) tool:

```sh
cargo all-features check
```

This is documented in [`feature-matrix.md`](feature-matrix.md). It is
not a required quality gate because the feature matrix creates a large target
directory; the standard `--all-features`, `--no-default-features`, and
individual-feature checks are mandatory.

Feature matrix:

| Features | `no_std` | needs `alloc` | needs `std` |
|----------|----------|---------------|-------------|
| *(none)* | ✅ | ❌ | ❌ |
| `rust` | ✅ | ✅ | ❌ |
| `swift` | ✅ | ✅ | ❌ |
| `go` | ✅ | ✅ | ❌ |
| `objc` | ✅ | ✅ | ❌ |
| `kotlin-native` | ✅ | ✅ | ❌ |
| `d` | ✅ | ✅ | ❌ |
| `jni` | ✅ | ✅ | ❌ |
| `ada` | ✅ | ✅ | ❌ |
| `fortran` | ✅ | ❌ | ❌ |
| `delphi` | ✅ | ✅ | ❌ |
| `ocaml` | ✅ | ❌ | ❌ |
| `coff` | ✅ | ❌ | ❌ |
| `encoding` | ✅ | ✅ | ❌ |
| `cpp-itanium` / `cpp-msvc` / `cpp-gnu-v2` | ✅ | ✅ | ❌ |
| `cpp` (all C++ dialects) | ✅ | ✅ | ❌ |
| default (`cpp`, `rust`, `swift`, `go`, `objc`, `kotlin-native`, `d`, `jni`, `ada`, `fortran`, `delphi`, `ocaml`, `coff`, `encoding`) | ✅ | ✅ | ❌ |


## Feature selection

All schemes are in-tree and can be enabled individually; there are no runtime
dependencies. The default feature set enables every backend. The crate is
`no_std` + `alloc` when any backend is enabled.

`_any` and `_cpp` are internal: the other features enable them. Do not enable them
yourself, they can change or go away in any release.

```toml
# only Rust, no C++/Swift/Go/Objective-C
demangler = { version = "0.4", default-features = false, features = ["rust"] }

# only Objective-C metadata/method parsing
demangler = { version = "0.4", default-features = false, features = ["objc"] }

# only the MSVC C++ parser/printer
demangler = { version = "0.4", default-features = false, features = ["cpp-msvc"] }

# only Itanium C++ and Go
demangler = { version = "0.4", default-features = false, features = ["cpp-itanium", "go"] }

# D and Java JNI, no C++/Swift/Go
demangler = { version = "0.4", default-features = false, features = ["d", "jni"] }

# PE/COFF decorations only (no allocator needed)
demangler = { version = "0.4", default-features = false, features = ["coff"] }
```

