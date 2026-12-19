#!/usr/bin/env bash
# ChatArk Rust 构建环境初始化脚本（隔离调用预装 wasm32-unknown-unknown 的 1.99.1 工具链）
# 作者：Chin_Jing1998；修订日期：2026-12-18（北京时间）
set -euo pipefail

TOOLCHAIN_BIN="${CHATARK_RUST_TOOLCHAIN_BIN:-$HOME/.rustup/toolchains/1.99.1-aarch64-apple-darwin/bin}"
if [ -d "$TOOLCHAIN_BIN" ]; then
  export PATH="$TOOLCHAIN_BIN:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
else
  export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
fi

if [ "${1:-}" = "--check" ]; then
  echo "rustc: $(rustc --version)"
  echo "cargo: $(cargo --version)"
  echo "trunk: $(trunk --version)"
  if command -v cargo-tauri >/dev/null 2>&1; then
    echo "tauri: $(cargo tauri --version)"
  else
    echo "tauri: NOT INSTALLED"
  fi
  SYSROOT="$(rustc --print sysroot)"
  if [ -d "$SYSROOT/lib/rustlib/wasm32-unknown-unknown" ]; then
    echo "wasm32-unknown-unknown: OK"
  else
    echo "wasm32-unknown-unknown: MISSING" >&2
    exit 1
  fi
fi
