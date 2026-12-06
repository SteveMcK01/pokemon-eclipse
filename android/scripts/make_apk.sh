#!/usr/bin/env bash
set -euo pipefail
engine=${1:?native library} out=${2:?output APK} keystore=${3:?test keystore}
app=/src/android/app
manifest="$app/src/main/AndroidManifest.xml"
java="$app/src/main/java"
[[ -f "$manifest" ]] || { manifest="$app/AndroidManifest.xml"; java="$app/java"; }
test -f "$manifest"
test -d "$java"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/assets" "$work/classes" "$work/dex" "$work/lib/arm64-v8a"
cp -a "$app/src/main/assets/." "$work/assets/"
if [[ -n "${ECLIPSE_LLVM_DIR:-}" && -f "$ECLIPSE_LLVM_DIR/libeclipse_llvm.so" ]]; then
    cp "$ECLIPSE_LLVM_DIR/libeclipse_llvm.so" "$work/lib/arm64-v8a/libeclipse_llvm.so"
    mkdir -p "$work/assets/llvm-include" "$work/assets/licenses"
    for header in "$ECLIPSE_LLVM_DIR"/include/*.h; do
        [[ -e "$header" ]] || continue
        base=$(basename "$header")
        [[ -e "$work/assets/llvm-include/$base" ]] || cp "$header" "$work/assets/llvm-include/$base"
    done
    for lic in "$ECLIPSE_LLVM_DIR"/licenses/*.txt; do
        [[ -e "$lic" ]] || continue
        cp "$lic" "$work/assets/licenses/"
    done
fi
# Only license notices and freestanding LLVM headers are bundled; game files remain user supplied.
"$BUILD_TOOLS_BIN/aapt2" compile --dir "$app/src/main/res" -o "$work/resources.zip"
"$BUILD_TOOLS_BIN/aapt2" link -o "$work/unsigned.apk" --manifest "$manifest" -I "$ANDROID_JAR" -A "$work/assets" \
    ${ECLIPSE_VERSION_CODE:+--version-code "$ECLIPSE_VERSION_CODE"} \
    ${ECLIPSE_VERSION_NAME:+--version-name "$ECLIPSE_VERSION_NAME"} \
    "$work/resources.zip"
mapfile -t sources < <(find "$java" -name '*.java' | LC_ALL=C sort)
((${#sources[@]} > 0))
javac -nowarn -encoding UTF-8 --release 11 -classpath "$ANDROID_JAR" -d "$work/classes" "${sources[@]}"
mapfile -t classes < <(find "$work/classes" -name '*.class' | LC_ALL=C sort)
"$BUILD_TOOLS_BIN/d8" --min-api 30 --lib "$ANDROID_JAR" --output "$work/dex" "${classes[@]}"
cp "$engine" "$work/lib/arm64-v8a/libzakuro_android.so"
for library in libadrenotools.so libhook_impl.so libmain_hook.so libfile_redirect_hook.so libgsl_alloc_hook.so; do
    mapfile -t found < <(find /work/adrenotools -type f -name "$library")
    ((${#found[@]} == 1))
    "$NDK_BIN/llvm-strip" -o "$work/lib/arm64-v8a/$library" "${found[0]}"
done
(cd "$work/dex" && zip -q "$work/unsigned.apk" classes.dex)
(cd "$work" && zip -q -r -0 unsigned.apk lib)
"$BUILD_TOOLS_BIN/zipalign" -P 16 -f 4 "$work/unsigned.apk" "$work/aligned.apk"
umask 077
# A release build passes its own password (and alias; empty = the keystore's only key) in the environment.
# Passwords go through env: so they never show in a process list. Unset keeps the local test key.
# ZAKURO_LINEAGE (release builds) proves the key descends from the old one, so installed apps update in place.
export ZAKURO_KEYSTORE_PASSWORD=${ZAKURO_KEYSTORE_PASSWORD:-android}
export ZAKURO_KEY_PASSWORD=${ZAKURO_KEY_PASSWORD:-$ZAKURO_KEYSTORE_PASSWORD}
key_alias=${ZAKURO_KEY_ALIAS-zakuro-android-test}
if [[ ! -f "$keystore" ]]; then
    keytool -genkeypair -storetype PKCS12 -keystore "$keystore" -storepass:env ZAKURO_KEYSTORE_PASSWORD \
        -keypass:env ZAKURO_KEY_PASSWORD -alias zakuro-android-test -keyalg RSA -keysize 4096 \
        -validity 10000 -dname 'CN=Zakuro Android Test'
fi
"$BUILD_TOOLS_BIN/apksigner" sign --ks "$keystore" --ks-pass env:ZAKURO_KEYSTORE_PASSWORD \
    --key-pass env:ZAKURO_KEY_PASSWORD \
    ${key_alias:+--ks-key-alias "$key_alias"} ${ZAKURO_LINEAGE:+--lineage "$ZAKURO_LINEAGE" --rotation-min-sdk-version 28 --v1-signing-enabled false --v2-signing-enabled false} \
    --out "$out" "$work/aligned.apk"
"$BUILD_TOOLS_BIN/apksigner" verify --verbose --print-certs "$out"
"$BUILD_TOOLS_BIN/zipalign" -c -P 16 4 "$out"
"$BUILD_TOOLS_BIN/aapt" dump badging "$out" > "$work/badging"
grep -q "package: name='io.github.stevemck01.pokemoneclipse'" "$work/badging"
grep -q "launchable-activity: name='io.github.zakuro.android.Launcher'" "$work/badging"
unzip -Z1 "$out" > "$work/entries"
grep -qx 'lib/arm64-v8a/libzakuro_android.so' "$work/entries"
if grep '^assets/' "$work/entries" | grep -Ev '^assets/(licenses/[A-Za-z0-9_.-]+\.txt|llvm-include/[A-Za-z0-9_.-]+\.h)$'; then
    echo 'Unexpected bundled assets' >&2; exit 1
fi
if [[ -n "${ECLIPSE_LLVM_DIR:-}" && -f "$ECLIPSE_LLVM_DIR/libeclipse_llvm.so" ]]; then
    grep -qx 'lib/arm64-v8a/libeclipse_llvm.so' "$work/entries"
fi
for library in libadrenotools.so libhook_impl.so libmain_hook.so libfile_redirect_hook.so libgsl_alloc_hook.so; do
    grep -qx "lib/arm64-v8a/$library" "$work/entries"
done
