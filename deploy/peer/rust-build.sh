# Source from the repository root. Every package lists its executables explicitly.
# Do not reuse a trial target or include fixtures, settings or signing material.
cp_configure_zig_musl() {
  local target="$1" zig script_dir rustflags
  [[ "$target" == x86_64-unknown-linux-musl ]] || return 0
  zig="${CLUSTERPILOT_ZIG:-}"
  [[ -n "$zig" ]] || return 0
  if [[ "$zig" != /* ]]; then
    zig="$(command -v "$zig" || true)"
  fi
  [[ -n "$zig" && -x "$zig" ]] || {
    printf 'CLUSTERPILOT_ZIG must name an executable Zig compiler.\n' >&2
    return 2
  }
  export CLUSTERPILOT_ZIG="$zig"
  script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../scripts" && pwd -P)"
  export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER="$script_dir/zig_musl_cc.sh"
  export CC_x86_64_unknown_linux_musl="$script_dir/zig_musl_cc.sh"
  export AR_x86_64_unknown_linux_musl="$script_dir/zig_musl_ar.sh"
  rustflags="${CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS:-}"
  case " $rustflags " in
    *' -C link-self-contained=no '*) ;;
    *) export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="${rustflags:+$rustflags }-C link-self-contained=no" ;;
  esac
}

cp_build_binaries() {
  local crate="$1" platform="$2" dest="$3"
  shift 3
  local target_dir="${CARGO_TARGET_DIR:-$PWD/$crate/target}" target name
  local -a build_options
  case "$platform" in
    linux) target=x86_64-unknown-linux-musl ;;
    mac) target=aarch64-apple-darwin ;;
    *) return 2 ;;
  esac
  cp_configure_zig_musl "$target" || return
  build_options=(--manifest-path "$crate/Cargo.toml" --target-dir "$target_dir" --target "$target" --locked --release)
  for name in "$@"; do build_options+=(--bin "$name"); done
  # Callers may check this function in an if/|| clause, which disables errexit.
  # Never copy a previous build when this invocation failed.
  CARGO_PROFILE_RELEASE_STRIP=none cargo build "${build_options[@]}" || return
  for name in "$@"; do
    install -m 755 "$target_dir/$target/release/$name" "$dest/$name" || return
    bash scripts/strip_rust_binary.sh "$platform" "$dest/$name" || {
      rm -f -- "$dest/$name"
      return 1
    }
  done
}
