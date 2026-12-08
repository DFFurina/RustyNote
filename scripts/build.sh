#!/usr/bin/env bash
# RustyNote 构建脚本（macOS / Linux）
#
# 用法：
#   bash scripts/build.sh                # release 构建（默认）
#   bash scripts/build.sh debug          # debug 构建
#   bash scripts/build.sh --help
#
# 目标目录：优先环境变量 RUSTYNOTE_TARGET_DIR；否则 target-<mode> 独立目录
# （Git Bash 下若 D:/RustyNote 存在则用 D:/RustyNote/target-<mode>）。
# 构建完成后把 rustynote / rnote 复制到 dist/<os>-<arch>/。

set -euo pipefail

usage() {
    cat <<'EOF'
RustyNote 构建脚本（macOS / Linux）

用法:
  bash scripts/build.sh [debug|release] [--help]

参数:
  debug|release   构建模式，默认 release
  --help, -h      打印本帮助

环境变量:
  RUSTYNOTE_TARGET_DIR   指定 CARGO_TARGET_DIR；不设时用 target-<mode> 独立目录
  RUSTYNOTE_JOBS         cargo -j 的并行度（可选）

产物:
  <target>/<profile>/rustynote、rnote
  dist/<os>-<arch>/rustynote、rnote（构建成功后自动复制）
EOF
}

mode="release"
for arg in "$@"; do
    case "$arg" in
        -h|--help|-Help|help) usage; exit 0 ;;
        debug|release) mode="$arg" ;;
        *) echo "[ERROR] 未知参数 '$arg'（--help 查看用法）" >&2; exit 2 ;;
    esac
done

err() {
    echo "[ERROR] $1" >&2
    exit 1
}

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
[ -d "$repo_root" ] || err "定位仓库根目录失败: $repo_root"

# 目标目录：环境变量优先，其次 D:/RustyNote/target-<mode>（Git Bash），最后仓库内 target-<mode>
target_name="target-$mode"
if [ -n "${RUSTYNOTE_TARGET_DIR:-}" ]; then
    target_dir="$RUSTYNOTE_TARGET_DIR"
elif [ -d "/d/RustyNote" ] && [ "$repo_root" != "/d/RustyNote" ]; then
    target_dir="/d/RustyNote/$target_name"
else
    target_dir="$repo_root/$target_name"
fi

# 平台与架构 -> dist 目录名（<os>-<arch>）
uname_s="$(uname -s)"
case "$uname_s" in
    Darwin) os_tag="macos" ;;
    Linux) os_tag="linux" ;;
    MINGW*|MSYS*|CYGWIN*) os_tag="windows" ;;
    *) err "识别不出该系统: $uname_s" ;;
esac

case "$(uname -m)" in
    x86_64|amd64) arch="x86_64" ;;
    arm64|aarch64) arch="arm64" ;;
    *) arch="$(uname -m)" ;;
esac

dist_dir="$repo_root/dist/$os_tag-$arch"

export CARGO_TARGET_DIR="$target_dir"

echo "RustyNote build"
echo "  mode       : $mode"
echo "  target dir : $target_dir"
echo "  dist dir   : $dist_dir"

cargo_args=(build --workspace)
[ "$mode" = "release" ] && cargo_args+=(--release)
[ -n "${RUSTYNOTE_JOBS:-}" ] && cargo_args+=(-j "$RUSTYNOTE_JOBS")

echo
echo "> cargo ${cargo_args[*]}"
cargo "${cargo_args[@]}" || err "cargo 构建失败，mode=$mode，target=$target_dir"

profile_dir="$mode"
mkdir -p "$dist_dir"

bins=(rustynote rnote)
copied=()
for b in "${bins[@]}"; do
    src="$target_dir/$profile_dir/$b"
    if [ ! -f "$src" ]; then
        err "找不到构建产物 $src（工作区里是否有 $b 这个 bin 目标？）"
    fi
    cp -f "$src" "$dist_dir/$b"
    copied+=("$dist_dir/$b")
done

echo
echo "构建完成：$mode"
for p in "${copied[@]}"; do
    echo "  $p"
done
