param(
    [string]$OutDir = "dist\LiteEdit",
    [string]$ZipPath = "",
    [switch]$Release,
    [switch]$SkipBuild,
    [string]$ExePath = ""
)

$ErrorActionPreference = 'Stop'
$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path
$Upstream = Join-Path $RepoRoot "upstream"
if (-not (Test-Path $Upstream)) {
    throw "Missing '$Upstream'. Run 'python prepare.py' first."
}

if (-not $SkipBuild) {
    $env:VSCODE_SRC = $Upstream
    Push-Location (Join-Path $RepoRoot "native")
    try {
        if ($Release) {
            cargo --config 'profile.release.opt-level="s"' --config 'profile.release.lto="thin"' --config 'profile.release.strip="symbols"' build --release -p app --locked
            if ($LASTEXITCODE) { throw "Release build failed with exit code $LASTEXITCODE" }
            $ExePath = Join-Path $RepoRoot "native\target\release\LiteEdit.exe"
        } else {
            cargo --config 'profile.dev.package.app.opt-level="s"' --config 'profile.dev.package.app.debug-assertions=false' --config 'profile.dev.incremental=false' --config 'profile.dev.debug=0' --config 'profile.dev.codegen-units=64' build -p app --locked
            if ($LASTEXITCODE) { throw "Compact dev build failed with exit code $LASTEXITCODE" }
            $ExePath = Join-Path $RepoRoot "native\target\debug\LiteEdit.exe"
        }
    } finally {
        Pop-Location
    }
}

if (-not $ExePath -or -not (Test-Path $ExePath)) {
    throw "Executable not found: '$ExePath'"
}

$OutFull = if ([IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $RepoRoot $OutDir }
if (Test-Path $OutFull) {
    Remove-Item -Recurse -Force $OutFull
}
New-Item -ItemType Directory -Force $OutFull | Out-Null

# Top-level files
Copy-Item -Force $ExePath (Join-Path $OutFull "LiteEdit.exe")
Copy-Item -Force (Join-Path $RepoRoot "scripts\install.bat") (Join-Path $OutFull "install.bat")
Copy-Item -Force (Join-Path $RepoRoot "scripts\uninstall.bat") (Join-Path $OutFull "uninstall.bat")
Copy-Item -Force (Join-Path $RepoRoot "LICENSE.txt") (Join-Path $OutFull "LICENSE.txt")
Copy-Item -Force (Join-Path $RepoRoot "NOTICE.txt") (Join-Path $OutFull "NOTICE.txt")

# resources\app
$AppDir = Join-Path $OutFull "resources\app"
New-Item -ItemType Directory -Force $AppDir | Out-Null
Copy-Item -Force (Join-Path $Upstream "package.json") (Join-Path $AppDir "package.json")
Copy-Item -Force (Join-Path $Upstream "LICENSE.txt") (Join-Path $AppDir "LICENSE.txt")
Copy-Item -Force (Join-Path $Upstream "ThirdPartyNotices.txt") (Join-Path $AppDir "ThirdPartyNotices.txt")

# Merge port\product.json overlay onto upstream\product.json (UTF-8 without BOM)
$baseProduct = Get-Content -Raw -Encoding UTF8 (Join-Path $Upstream "product.json") | ConvertFrom-Json
$overlayPath = Join-Path $RepoRoot "port\product.json"
if (Test-Path $overlayPath) {
    $overlay = Get-Content -Raw -Encoding UTF8 $overlayPath | ConvertFrom-Json
    foreach ($prop in $overlay.PSObject.Properties) {
        if ($baseProduct.PSObject.Properties[$prop.Name]) {
            $baseProduct.$($prop.Name) = $prop.Value
        } else {
            $baseProduct | Add-Member -MemberType NoteProperty -Name $prop.Name -Value $prop.Value
        }
    }
}
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText((Join-Path $AppDir "product.json"), ($baseProduct | ConvertTo-Json -Depth 20), $utf8NoBom)

# Codicons (both src SVGs/mapping.json for codicons.rs and dist)
$codiconsSrc = Join-Path $Upstream "node_modules\@vscode\codicons"
$codiconsDst = Join-Path $AppDir "node_modules\@vscode\codicons"
New-Item -ItemType Directory -Force $codiconsDst | Out-Null
Copy-Item -Recurse -Force (Join-Path $codiconsSrc "src") (Join-Path $codiconsDst "src")
Copy-Item -Recurse -Force (Join-Path $codiconsSrc "dist") (Join-Path $codiconsDst "dist")

# ripgrep
$rgDstParent = Join-Path $AppDir "node_modules\@vscode"
Copy-Item -Recurse -Force (Join-Path $Upstream "node_modules\@vscode\ripgrep-universal") (Join-Path $rgDstParent "ripgrep-universal")

# Static built-in extensions (themes, grammars, language configs, icon themes)
$excludedExtensions = @(
    'css-language-features',
    'debug-auto-launch',
    'debug-server-ready',
    'emmet',
    'git',
    'github',
    'github-authentication',
    'grunt',
    'gulp',
    'html-language-features',
    'ipynb',
    'jake',
    'json-language-features',
    'markdown-language-features',
    'merge-conflict',
    'mermaid-markdown-features',
    'microsoft-authentication',
    'notebook-renderers',
    'pdf-preview',
    'php-language-features',
    'references-view',
    'simple-browser',
    'terminal-suggest',
    'tunnel-forwarding',
    'types',
    'typescript-language-features',
    'vscode-api-tests',
    'vscode-colorize-perf-tests',
    'vscode-test-resolver'
)
$extDst = Join-Path $AppDir "extensions"
New-Item -ItemType Directory -Force $extDst | Out-Null
Get-ChildItem (Join-Path $Upstream "extensions") -Directory | Where-Object { $excludedExtensions -notcontains $_.Name } | ForEach-Object {
    Copy-Item -Recurse -Force $_.FullName (Join-Path $extDst $_.Name)
}

Write-Host "Staged portable LiteEdit package at: $OutFull"

if ($ZipPath) {
    $ZipFull = if ([IO.Path]::IsPathRooted($ZipPath)) { $ZipPath } else { Join-Path $RepoRoot $ZipPath }
    $ZipParent = Split-Path -Parent $ZipFull
    if ($ZipParent -and -not (Test-Path $ZipParent)) {
        New-Item -ItemType Directory -Force $ZipParent | Out-Null
    }
    Compress-Archive -Path "$OutFull\*" -DestinationPath $ZipFull -Force
    Write-Host "Created release archive: $ZipFull"
}
