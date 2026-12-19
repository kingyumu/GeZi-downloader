#!/usr/bin/env bash
# 构建 x86 / arm 双架构原生后端与前端，并用 fnpack 打包成飞牛 fpk。
# 可选环境变量：
#   TARGETS="x86 arm"                  要构建的平台（默认两者都构建）
#   FNOS_SIGN_KEY / FNOS_SIGN_CERT     签名私钥 / 证书
#   FNOS_SIGN_DIR                      自动在该目录查找唯一的 *.key / *.crt
#   FNOS_NOSIGN=1                      跳过签名（仅本地调试）
#   FPK_OUT_DIR                        fpk 输出目录
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BACKEND="$ROOT/backend"
FRONTEND="$ROOT/frontend"
PACK_SRC="$ROOT/fpk"
BUILD_DIR="$ROOT/dist-fpk"
DEFAULT_SIGN_DIR="/vol1/1000/资源/fnos-signing"
OUT_DIR="${FPK_OUT_DIR:-$DEFAULT_SIGN_DIR}"
FNOS_BASE="/app/si-diyu-gezi/"
APP_ID="si.diyu.gezi"
BIN_NAME="gezi-backend"

if [ -z "${FNOS_SIGN_DIR:-}" ] && [ -d "$DEFAULT_SIGN_DIR" ]; then
  FNOS_SIGN_DIR="$DEFAULT_SIGN_DIR"
fi

if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091
  source "$HOME/.cargo/env"
fi
export PATH="$HOME/.cargo/bin:$HOME/musl-cross/x86_64-linux-musl-cross/bin:$HOME/musl-cross/aarch64-linux-musl-cross/bin:$PATH"
export CARGO_HOME="${CARGO_HOME:-/vol1/@appshare/Harness/demo/.cargo-home}"

mkdir -p "$OUT_DIR" "$BUILD_DIR"

if ! command -v cargo >/dev/null 2>&1; then
  echo "错误：未找到 cargo，请先安装 Rust 工具链" >&2
  exit 1
fi

echo "==> 构建前端（base=$FNOS_BASE）"
cd "$FRONTEND"
if [ ! -d node_modules ]; then
  npm install --no-audit --no-fund
fi
FNOS_BASE="$FNOS_BASE" npm run build

TARGETS="${TARGETS:-x86 arm}"
declare -A TRIPLE=( [x86]="x86_64-unknown-linux-musl" [arm]="aarch64-unknown-linux-musl" )
declare -A PLATFORM=( [x86]="x86" [arm]="arm" )
declare -A PREFIX=( [x86]="x86_64-linux-musl" [arm]="aarch64-linux-musl" )

for label in $TARGETS; do
  triple="${TRIPLE[$label]:-}"
  prefix="${PREFIX[$label]:-}"
  if [ -z "$triple" ]; then
    echo "错误：未知目标平台 $label（可选：x86 arm）" >&2
    exit 1
  fi
  if ! command -v "${prefix}-gcc" >/dev/null 2>&1; then
    echo "错误：缺少 ${prefix}-gcc 交叉编译器（$HOME/musl-cross）" >&2
    exit 1
  fi
  echo "==> 交叉编译 $triple"
  cd "$BACKEND"
  rustup target add "$triple" >/dev/null 2>&1 || true
  if [ "$label" = "x86" ]; then
    export CC_x86_64_unknown_linux_musl="${prefix}-gcc"
    export AR_x86_64_unknown_linux_musl="${prefix}-ar"
  else
    export CC_aarch64_unknown_linux_musl="${prefix}-gcc"
    export AR_aarch64_unknown_linux_musl="${prefix}-ar"
  fi
  cargo build --release --target "$triple"
  bin="$BACKEND/target/$triple/release/$BIN_NAME"
  if command -v "${prefix}-strip" >/dev/null 2>&1; then
    "${prefix}-strip" "$bin" || true
  fi
  ls -lh "$bin"
done

if ! command -v fnpack >/dev/null 2>&1; then
  echo "==> 未找到 fnpack，仅完成二进制构建。"
  exit 0
fi

APP_VER="$(sed -n 's/^version[[:space:]]*=[[:space:]]*//p' "$PACK_SRC/manifest" | head -1 | tr -d '[:space:]')"
APP_VER="${APP_VER:-0.0.0}"

SIGN_ARGS=()
if [ "${FNOS_NOSIGN:-0}" = "1" ]; then
  SIGN_ARGS+=(--nosign)
else
  KEY="${FNOS_SIGN_KEY:-}"
  CERT="${FNOS_SIGN_CERT:-}"
  if [ -z "$KEY" ] || [ -z "$CERT" ]; then
    if [ -n "${FNOS_SIGN_DIR:-}" ] && [ -d "$FNOS_SIGN_DIR" ]; then
      mapfile -t _keys < <(find "$FNOS_SIGN_DIR" -maxdepth 1 -type f \( -name '*.key' -o -name '*.pem' \) | sort)
      mapfile -t _certs < <(find "$FNOS_SIGN_DIR" -maxdepth 1 -type f \( -name '*.crt' -o -name '*.cer' \) | sort)
      if [ "${#_keys[@]}" -eq 1 ] && [ "${#_certs[@]}" -eq 1 ]; then
        KEY="${_keys[0]}"
        CERT="${_certs[0]}"
      fi
    fi
  fi
  if [ -n "$KEY" ] && [ -n "$CERT" ]; then
    SIGN_ARGS+=(--key "$KEY" --cert "$CERT")
  else
    echo "警告：未指定签名证书，将使用 fnpack 已导入的默认证书" >&2
  fi
fi

for label in $TARGETS; do
  platform="${PLATFORM[$label]}"
  triple="${TRIPLE[$label]}"
  bin="$BACKEND/target/$triple/release/$BIN_NAME"
  staging="$BUILD_DIR/staging-$label"
  pack_tmp="$BUILD_DIR/_pack-$label"

  echo "==> 组装 $label ($platform)"
  rm -rf "$staging" "$pack_tmp"
  mkdir -p "$staging" "$pack_tmp"
  cp -a "$PACK_SRC/." "$staging/"

  # manifest 平台字段
  python3 - "$staging/manifest" "$platform" <<'PY'
import re, sys
path, platform = sys.argv[1], sys.argv[2]
with open(path, 'r', encoding='utf-8') as f:
    text = f.read()
if re.search(r'(?m)^platform\s*=', text):
    text = re.sub(r'(?m)^platform\s*=.*$', f'platform              = {platform}', text)
else:
    text = text.rstrip('\r\n') + f'\nplatform              = {platform}\n'
text = text.replace('\r\n', '\n').replace('\r', '\n')
with open(path, 'w', encoding='utf-8', newline='\n') as f:
    f.write(text)
PY

  mkdir -p "$staging/app/server" "$staging/app/www"
  rm -rf "$staging/app/www"
  cp -a "$FRONTEND/dist" "$staging/app/www"
  cp -f "$bin" "$staging/app/server/$BIN_NAME"
  chmod 755 "$staging/app/server/$BIN_NAME"
  chmod 755 "$staging/cmd/"* 2>/dev/null || true

  echo "==> fnpack build ($label)"
  (cd "$pack_tmp" && fnpack build --directory "$staging" "${SIGN_ARGS[@]}")
  fpk="$(find "$pack_tmp" -maxdepth 2 -type f -name '*.fpk' | sort | head -1)"
  if [ -z "$fpk" ]; then
    echo "错误：未找到 fnpack 输出的 fpk ($label)" >&2
    exit 1
  fi
  dest="$OUT_DIR/$APP_ID-$label-$APP_VER.fpk"
  mv -f "$fpk" "$dest"
  rm -rf "$pack_tmp" "$staging"
  echo "已生成: $dest"
done

echo "==> 完成"
ls -lh "$OUT_DIR"/*.fpk
