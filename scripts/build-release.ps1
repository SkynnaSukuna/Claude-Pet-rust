#Requires -Version 5.1
<#
.SYNOPSIS
Tests, builds and packages the Windows x64/MSVC release.
.PARAMETER SkipBuild
Packages target/x86_64-pc-windows-msvc/release/clawdpet.exe without running Cargo.
#>
[CmdletBinding()]
param([switch]$SkipBuild)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:OS -ne 'Windows_NT') { throw 'This release script requires Windows.' }
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

function Write-Zip {
    param([string]$Path, [System.Collections.IDictionary]$Files, [string]$Readme = '')
    $stream = [System.IO.File]::Open($Path, [System.IO.FileMode]::Create)
    $zip = [System.IO.Compression.ZipArchive]::new($stream, [System.IO.Compression.ZipArchiveMode]::Create, $false)
    try {
        foreach ($name in $Files.Keys) {
            $null = [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $zip, $Files[$name], $name, [System.IO.Compression.CompressionLevel]::Optimal)
        }
        if ($Readme) {
            $entry = $zip.CreateEntry('README.txt')
            $writer = [System.IO.StreamWriter]::new($entry.Open(), [System.Text.UTF8Encoding]::new($false))
            try { $writer.Write($Readme) } finally { $writer.Dispose() }
        }
    } finally { $zip.Dispose(); $stream.Dispose() }
}

$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$targetDir = Join-Path $root 'target'
$binary = Join-Path $targetDir "$target/release/clawdpet.exe"
$dist = Join-Path $root 'dist'
$oldFlags = $env:RUSTFLAGS
$hadFlags = Test-Path Env:RUSTFLAGS
$oldEncodedFlags = $env:CARGO_ENCODED_RUSTFLAGS
$hadEncodedFlags = Test-Path Env:CARGO_ENCODED_RUSTFLAGS

Push-Location -LiteralPath $root
try {
    $manifest = Get-Content -LiteralPath 'Cargo.toml' -Raw
    $package = [regex]::Match($manifest, '(?ms)^\[package\]\s*$(.*?)(?=^\[|\z)').Groups[1].Value
    $version = [regex]::Match($package, '(?m)^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.+-]+)?)"').Groups[1].Value
    if (-not $version) { throw 'Cannot read the package version from Cargo.toml.' }

    # Keep caller flags, with the static CRT setting applied last.
    $env:RUSTFLAGS = ($oldFlags + ' -C target-feature=+crt-static').Trim()
    if ($hadEncodedFlags) {
        $separator = [string][char]31
        $env:CARGO_ENCODED_RUSTFLAGS = (@($oldEncodedFlags, '-C', 'target-feature=+crt-static') | Where-Object { $_ }) -join $separator
    }
    if (-not $SkipBuild) {
        & cargo test --locked --target $target --target-dir $targetDir
        if ($LASTEXITCODE -ne 0) { throw "cargo test failed ($LASTEXITCODE)." }
        & cargo build --locked --release --target $target --target-dir $targetDir --bin clawdpet
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)." }
    }
    if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) {
        throw "Missing explicit-target release binary: $binary. Run this script without -SkipBuild first."
    }

    # Explicit allowlists keep legacy Python code, diagnostics and build caches out.
    $source = [ordered]@{}
    foreach ($name in @('Cargo.toml', 'Cargo.lock', 'README.md', 'CHANGELOG.md', 'RELEASE_NOTES.md', '.gitignore', '.gitattributes', 'THIRD_PARTY_NOTICES.md')) {
        $file = Get-Item -LiteralPath (Join-Path $root $name)
        $source[$name] = $file.FullName
    }
    $directories = [ordered]@{
        'src' = @('.rs', '.js', '.rgba')
        'tests' = @('.rs')
        'examples' = @('.rs')
        'scripts' = @('.ps1', '.py')
        'assets' = @('.png', '.svg', '.gif', '.webp')
        'licenses' = @('.txt', '.md')
        'docs' = @('.md', '.png', '.jpg', '.jpeg', '.gif', '.webp', '.svg')
        '.github' = @('.yml', '.yaml', '.md')
    }
    foreach ($directory in $directories.Keys) {
        $files = Get-ChildItem -LiteralPath (Join-Path $root $directory) -Recurse -File -Force
        foreach ($file in $files) {
            $relative = $file.FullName.Substring($root.Length + 1).Replace('\', '/')
            if ($relative -match '(^|/)(\.git|target[^/]*|__pycache__|\.pytest_cache|\.venv)(/|$)') { continue }
            if ($file.Extension.ToLowerInvariant() -notin $directories[$directory]) { continue }
            $source[$relative] = $file.FullName
        }
    }
    $licenseNames = @($source.Keys | Where-Object { $_ -like 'licenses/*' })
    if ($licenseNames.Count -eq 0) { throw 'The licenses directory must contain the third-party license texts.' }

    $null = New-Item -ItemType Directory -Path $dist -Force
    $exe = Join-Path $dist 'clawdpet.exe'
    # Leave an identical executable in place so repackaging also works while it is running.
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf) -or
        (Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash -ne
        (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash) {
        Copy-Item -LiteralPath $binary -Destination $exe -Force
    }
    $runtime = [ordered]@{ 'clawdpet.exe' = $exe; 'THIRD_PARTY_NOTICES.md' = $source['THIRD_PARTY_NOTICES.md'] }
    foreach ($name in $licenseNames) { $runtime[$name] = $source[$name] }
    $runtimeZip = Join-Path $dist "clawdpet-$version-windows-x64.zip"
    $sourceZip = Join-Path $dist "Claude-Pet-rust-$version-source.zip"
    $readme = @"
clawdpet $version — Windows x64

Запуск: распакуйте архив и откройте clawdpet.exe. Установка не нужна.
Меню: правая кнопка мыши по питомцу или значку в трее.
Погладить рукой: Ctrl + левая кнопка мыши; удерживайте для повторения.
Сезонные сцены включаются через пункт «Сезонные моды».
Снежок зимой: левый Ctrl + ЛКМ по рабочему столу; взмах мыши задаёт направление.
Перенос снега: зажмите ЛКМ на снегу, перенесите на другой монитор и отпустите.
Новая версия: питомец говорит update, пункт Update в меню открывает GitHub-релиз.
Выход: пункт Quit в меню.
Настройки: %APPDATA%\clawdpet\settings.ini

Это расширенный форк Nomadvorga/Claude-Pet (ветка rust).
Исходники этой сборки: Claude-Pet-rust-$version-source.zip рядом с архивом.
Авторы и сторонние ресурсы: THIRD_PARTY_NOTICES.md, условия — в licenses/.
"@
    Write-Zip -Path $runtimeZip -Files $runtime -Readme $readme
    Write-Zip -Path $sourceZip -Files $source
    $checksums = foreach ($file in @($exe, $runtimeZip, $sourceZip)) {
        '{0}  {1}' -f (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant(), (Split-Path -Leaf $file)
    }
    [System.IO.File]::WriteAllLines((Join-Path $dist 'SHA256SUMS.txt'), [string[]]$checksums, [System.Text.Encoding]::ASCII)
    Write-Host "Release $version prepared in $dist ($($source.Count) source files)."
} finally {
    if ($hadFlags) { $env:RUSTFLAGS = $oldFlags } else { Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue }
    if ($hadEncodedFlags) { $env:CARGO_ENCODED_RUSTFLAGS = $oldEncodedFlags } else { Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue }
    Pop-Location
}
