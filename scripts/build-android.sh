#!/usr/bin/env bash
# 本地 Android 构建。环境：JDK 17+、Android SDK（platform 37.0 / build-tools 37 / NDK r27c）。
#
# 用法：
#   scripts/build-android.sh            # 出 release 包（需 keystore.properties）
#   scripts/build-android.sh --debug    # 出 debug 包，可直接装，但体积大
set -euo pipefail
cd "$(dirname "$0")/.."

export ANDROID_HOME="${ANDROID_HOME:-/opt/android-sdk}"
export NDK_HOME="${NDK_HOME:-$ANDROID_HOME/ndk/27.2.12479018}"
export PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"

MODE="release"
if [ "${1:-}" = "--debug" ]; then
  MODE="debug"
fi

if [ ! -d "$NDK_HOME" ]; then
  echo "缺少 NDK：$NDK_HOME" >&2
  exit 1
fi

if [ "$MODE" = "release" ] && [ ! -f src-tauri/gen/android/keystore.properties ]; then
  cat >&2 <<'EOF'
缺少 src-tauri/gen/android/keystore.properties。
先建一个（口令自定，不进版本库）：

  keytool -genkeypair -v -keystore src-tauri/gen/android/keystore/worldloom.jks \
    -alias worldloom -keyalg RSA -keysize 2048 -validity 10000 \
    -storepass <口令> -keypass <口令> -dname "CN=Worldloom, O=Worldloom, C=CN"

  然后写 src-tauri/gen/android/keystore.properties：
    storeFile=keystore/worldloom.jks
    storePassword=<口令>
    keyAlias=worldloom
    keyPassword=<口令>

或者直接跑 `scripts/build-android.sh --debug`。
EOF
  exit 1
fi

pnpm install --frozen-lockfile
# 已经 init 过就不要重复生成，避免覆盖手改过的 signingConfig。
[ -d src-tauri/gen/android/app ] || pnpm tauri android init --ci

# 只出 arm64：覆盖绝大多数在用设备，构建时间与包体都可控。
if [ "$MODE" = "debug" ]; then
  pnpm tauri android build --debug --apk --target aarch64
else
  pnpm tauri android build --apk --target aarch64
fi

echo
echo "APK:"
find src-tauri/gen/android/app/build/outputs/apk -name '*.apk' -printf '  %p  (%s bytes)\n'
