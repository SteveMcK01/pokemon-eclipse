# -Keystore signs with that PKCS12 file instead of the throwaway key in the zakuro-android-test-key volume;
# its password comes from ZAKURO_KEYSTORE_PASSWORD and its alias from ZAKURO_KEY_ALIAS (empty = its only key).
param([string]$OutputDirectory = '', [string]$Image = '', [string]$Keystore = '')
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$repo = (Resolve-Path "$PSScriptRoot/../..").Path
if (!$OutputDirectory) { $OutputDirectory = Join-Path $repo 'build/android' }
$out = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Force $out | Out-Null
$run = (Get-Date -Format 'yyyyMMdd-HHmmss') + '-' + [guid]::NewGuid().ToString('N').Substring(0,8)
$log = Join-Path $out "build-$run.log"
function Invoke-Docker([string[]]$Arguments) {
    & docker @Arguments 2>&1 | Tee-Object -FilePath $log -Append | Out-Host
    $code = $LASTEXITCODE
    if ($code -ne 0) { exit $code }
}
if (!$Image) {
    $hash = (Get-FileHash "$PSScriptRoot/Containerfile" -Algorithm SHA256).Hash.ToLower().Substring(0,12)
    $Image = "zakuro-android-toolchain:$hash"
    Invoke-Docker @('build','--platform','linux/amd64','-f',"$PSScriptRoot/Containerfile",'-t',$Image,$PSScriptRoot)
}
$apk = "zakuro-android-test-$run.apk"
$keyMount = if ($Keystore) { "type=bind,source=$([IO.Path]::GetFullPath($Keystore)),target=/keys/test.p12,readonly" } else { 'type=volume,source=zakuro-android-test-key,target=/keys' }
$lineageEnv = if ($env:ZAKURO_LINEAGE) { "ZAKURO_LINEAGE=$($env:ZAKURO_LINEAGE)" } else { 'ZAKURO_LINEAGE=' }
$llvmEnv = if (Test-Path (Join-Path $repo '.cache/android-llvm/libeclipse_llvm.so')) { 'ECLIPSE_LLVM_DIR=/src/.cache/android-llvm' } else { 'ECLIPSE_LLVM_DIR=' }
Invoke-Docker @('run','--rm','--platform','linux/amd64',
    '--mount',"type=bind,source=$repo,target=/src,readonly",
    '--mount',"type=bind,source=$out,target=/out",
    '--mount','type=volume,source=zakuro-android-work,target=/work',
    '--mount',$keyMount,
    '-e','ZAKURO_KEYSTORE_PASSWORD','-e','ZAKURO_KEY_PASSWORD','-e','ZAKURO_KEY_ALIAS',
    '-e','ECLIPSE_VERSION_CODE','-e','ECLIPSE_VERSION_NAME',
    '-e',$llvmEnv,
    '-e',$lineageEnv,
    '-e','HOME=/work','-e','CARGO_HOME=/work/cargo','-e','CARGO_TARGET_DIR=/work/target',
    $Image,'bash','/src/android/scripts/inside.sh',$apk)
Write-Host "APK: $(Join-Path $out $apk)"
Write-Host "Log: $log"
