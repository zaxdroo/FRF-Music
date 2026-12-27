[CmdletBinding()]
param(
    [switch]$IncludeX86_64,
    [switch]$Arm64Only,
    [switch]$DebugBuild,
    [switch]$SkipRust,
    [string]$OutApk = ""
)

$ErrorActionPreference = 'Stop'

$ProjectRoot = $PSScriptRoot
if (-not $OutApk) { $OutApk = Join-Path (Split-Path -Parent $PSScriptRoot) "FRF-Music-Rust.apk" }
$SdkDir = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
$NdkDir = "$SdkDir\ndk\30.0.16248370"
$NdkBin = "$NdkDir\toolchains\llvm\prebuilt\windows-x86_64\bin"
$Jdk21 = "C:\Program Files\Eclipse Adoptium\jdk-21.0.10.7-hotspot"

if (Test-Path $Jdk21) {
    $env:JAVA_HOME = $Jdk21
    $env:Path = "$Jdk21\bin;$env:Path"
}
$env:ANDROID_HOME = $SdkDir
$env:ANDROID_SDK_ROOT = $SdkDir
$env:ANDROID_NDK_HOME = $NdkDir

# Compiler and linker for each Android target, taken from this machine's NDK.
foreach ($abi in @(
        @{ Triple = "aarch64-linux-android"; Clang = "aarch64-linux-android26" },
        @{ Triple = "armv7-linux-androideabi"; Clang = "armv7a-linux-androideabi26" },
        @{ Triple = "x86_64-linux-android"; Clang = "x86_64-linux-android26" })) {
    $t = $abi.Triple
    $key = $t.Replace("-", "_")
    Set-Item "env:CC_$key" "$NdkBin\$($abi.Clang)-clang.cmd"
    Set-Item "env:CXX_$key" "$NdkBin\$($abi.Clang)-clang++.cmd"
    Set-Item "env:AR_$key" "$NdkBin\llvm-ar.exe"
    Set-Item "env:CARGO_TARGET_$($key.ToUpper())_LINKER" "$NdkBin\$($abi.Clang)-clang.cmd"
    Set-Item "env:CARGO_TARGET_$($key.ToUpper())_AR" "$NdkBin\llvm-ar.exe"
    # Keep your user name and folder names out of the built library (added to the
    # flags in .cargo/config.toml).
    $repo = Split-Path -Parent $PSScriptRoot
    Set-Item "env:CARGO_TARGET_$($key.ToUpper())_RUSTFLAGS" "--remap-path-prefix=$env:USERPROFILE=~ --remap-path-prefix=$repo=frf"
}
Remove-Item env:RUSTFLAGS -ErrorAction SilentlyContinue

$targets = if ($Arm64Only) {
    @(@{ Triple = "aarch64-linux-android"; Abi = "arm64-v8a" })
} else {
    @(
        @{ Triple = "aarch64-linux-android"; Abi = "arm64-v8a" },
        @{ Triple = "armv7-linux-androideabi"; Abi = "armeabi-v7a" }
    )
}
if ($IncludeX86_64) {
    $targets += @{ Triple = "x86_64-linux-android"; Abi = "x86_64" }
}

$profile = if ($DebugBuild) { "debug" } else { "release" }
$jniLibsRoot = Join-Path $ProjectRoot "app\src\main\jniLibs"
$llvmStrip = Join-Path $NdkBin "llvm-strip.exe"

Push-Location $ProjectRoot
try {
    if (-not $SkipRust) {
        $installedTargets = @(& rustup target list --installed | ForEach-Object { $_.ToString().Trim() })
        foreach ($t in $targets) {
            if ($installedTargets -notcontains $t.Triple) {
                Write-Host "[FRF] Installing Rust target $($t.Triple)..." -ForegroundColor Cyan
                & rustup target add $t.Triple
                if ($LASTEXITCODE -ne 0) { throw "rustup target add $($t.Triple) failed" }
            }
        }

        foreach ($t in $targets) {
            Write-Host "[FRF] Building Rust native library for $($t.Triple) ($($t.Abi)) [$profile]..." -ForegroundColor Cyan
            $cargoArgs = @("build", "--target", $t.Triple)
            if (-not $DebugBuild) { $cargoArgs += "--release" }
            & cargo @cargoArgs
            if ($LASTEXITCODE -ne 0) { throw "cargo build failed for $($t.Triple)" }

            $srcSo = Join-Path $ProjectRoot "target\$($t.Triple)\$profile\libfrf_music_android.so"
            if (-not (Test-Path $srcSo)) {
                throw "Expected native library not found: $srcSo"
            }

            $abiDir = Join-Path $jniLibsRoot $t.Abi
            New-Item -ItemType Directory -Force -Path $abiDir | Out-Null
            $dstSo = Join-Path $abiDir "libfrf_music_android.so"
            Copy-Item $srcSo $dstSo -Force

            if (-not $DebugBuild -and (Test-Path $llvmStrip)) {
                & $llvmStrip --strip-unneeded $dstSo
                if ($LASTEXITCODE -ne 0) {
                    Write-Warning "llvm-strip returned $LASTEXITCODE for $dstSo (continuing)"
                }
            }

            $sizeMb = [Math]::Round((Get-Item $dstSo).Length / 1MB, 2)
            Write-Host "[FRF] Staged $dstSo ($sizeMb MiB)" -ForegroundColor Green
        }
    }

    $abiList = ($targets | ForEach-Object { $_.Abi }) -join ","
    $gradleTask = if ($DebugBuild) { "assembleDebug" } else { "assembleRelease" }
    Write-Host "[FRF] Running Gradle $gradleTask (-Pabis=$abiList)..." -ForegroundColor Cyan
    & .\gradlew.bat $gradleTask "-Pabis=$abiList" --no-daemon
    if ($LASTEXITCODE -ne 0) { throw "Gradle $gradleTask failed" }

    $apkRel = if ($DebugBuild) {
        "app\build\outputs\apk\debug\app-debug.apk"
    } else {
        "app\build\outputs\apk\release\app-release.apk"
    }
    $builtApk = Join-Path $ProjectRoot $apkRel
    if (-not (Test-Path $builtApk)) {
        throw "Expected APK not found: $builtApk"
    }

    $outDir = Split-Path -Parent $OutApk
    if ($outDir -and -not (Test-Path $outDir)) {
        New-Item -ItemType Directory -Force -Path $outDir | Out-Null
    }
    Copy-Item $builtApk $OutApk -Force

    # Verify APK signature using Android SDK build-tools apksigner
    $buildToolsDir = Get-ChildItem "$SdkDir\build-tools" -Directory | Sort-Object Name -Descending | Select-Object -First 1
    if ($buildToolsDir) {
        $apksigner = Join-Path $buildToolsDir.FullName "apksigner.bat"
        if (Test-Path $apksigner) {
            Write-Host "[FRF] Verifying APK signature..." -ForegroundColor Cyan
            & $apksigner verify --print-certs $OutApk
            if ($LASTEXITCODE -ne 0) { throw "apksigner verify failed!" }
        }
    }

    $apkMb = [Math]::Round((Get-Item $OutApk).Length / 1MB, 2)
    Write-Host "[FRF] SUCCESS: $OutApk ($apkMb MiB)" -ForegroundColor Green
} finally {
    Pop-Location
}
