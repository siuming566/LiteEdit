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

# Build trimmed runtime assets in a temporary folder, then pack into resources.zip
$AppTemp = Join-Path ([IO.Path]::GetTempPath()) ("liteedit-app-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $AppTemp | Out-Null
try {
    Copy-Item -Force (Join-Path $Upstream "package.json") (Join-Path $AppTemp "package.json")
    Copy-Item -Force (Join-Path $Upstream "LICENSE.txt") (Join-Path $AppTemp "LICENSE.txt")
    Copy-Item -Force (Join-Path $Upstream "ThirdPartyNotices.txt") (Join-Path $AppTemp "ThirdPartyNotices.txt")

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
    # Stamp build commit and UTC timestamp into packaged product.json
    $commit = if ($env:GITHUB_SHA) { $env:GITHUB_SHA.Trim() } else { (git -C $RepoRoot rev-parse HEAD 2>$null | Out-String).Trim() }
    if ($commit) {
        if ($baseProduct.PSObject.Properties["commit"]) {
            $baseProduct.commit = $commit
        } else {
            $baseProduct | Add-Member -MemberType NoteProperty -Name "commit" -Value $commit
        }
    }
    $buildDate = [DateTime]::UtcNow.ToString("yyyy-MM-ddTHH:mm:ss.fffZ")
    if ($baseProduct.PSObject.Properties["date"]) {
        $baseProduct.date = $buildDate
    } else {
        $baseProduct | Add-Member -MemberType NoteProperty -Name "date" -Value $buildDate
    }

    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::WriteAllText((Join-Path $AppTemp "product.json"), ($baseProduct | ConvertTo-Json -Depth 20), $utf8NoBom)

    # Codicons: only src/icons/*.svg and src/template/mapping.json (used by codicons.rs)
    $codiconsSrc = Join-Path $Upstream "node_modules\@vscode\codicons\src"
    $codiconsIconsDst = Join-Path $AppTemp "node_modules\@vscode\codicons\src\icons"
    $codiconsTplDst = Join-Path $AppTemp "node_modules\@vscode\codicons\src\template"
    New-Item -ItemType Directory -Force $codiconsIconsDst, $codiconsTplDst | Out-Null
    Copy-Item -Force (Join-Path $codiconsSrc "icons\*.svg") $codiconsIconsDst
    Copy-Item -Force (Join-Path $codiconsSrc "template\mapping.json") (Join-Path $codiconsTplDst "mapping.json")

    # ripgrep: Windows x64 only
    $rgSrc = Join-Path $Upstream "node_modules\@vscode\ripgrep-universal"
    $rgDst = Join-Path $AppTemp "node_modules\@vscode\ripgrep-universal"
    $rgBinDst = Join-Path $rgDst "bin\win32-x64"
    New-Item -ItemType Directory -Force $rgBinDst | Out-Null
    Copy-Item -Force (Join-Path $rgSrc "bin\win32-x64\rg.exe") (Join-Path $rgBinDst "rg.exe")
    Copy-Item -Force (Join-Path $rgSrc "LICENSE") (Join-Path $rgDst "LICENSE")
    Copy-Item -Force (Join-Path $rgSrc "package.json") (Join-Path $rgDst "package.json")

    # Static built-in extensions: runtime assets only (themes, grammars, language configs, icon themes)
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
    $keepExts = @('.json', '.svg', '.woff', '.woff2', '.ttf', '.png', '.jpg', '.jpeg', '.gif', '.ico')
    $extRoot = Join-Path $Upstream "extensions"
    $extDstRoot = Join-Path $AppTemp "extensions"
    New-Item -ItemType Directory -Force $extDstRoot | Out-Null
    Get-ChildItem $extRoot -Directory | Where-Object { $excludedExtensions -notcontains $_.Name } | ForEach-Object {
        $extDir = $_
        Get-ChildItem $extDir.FullName -Recurse -File | Where-Object {
            $rel = $_.FullName.Substring($extDir.FullName.Length + 1)
            ($keepExts -contains $_.Extension.ToLowerInvariant()) -and
            ($rel -notmatch '(?i)(^|\\)(test|tests|__tests__|src|out|dist|node_modules|build)(\\|$)') -and
            ($_.Name -notmatch '(?i)^(tsconfig|cgmanifest|package-lock|\.eslintrc)')
        } | ForEach-Object {
            $relFromExtensions = $_.FullName.Substring($extRoot.Length + 1)
            $dstFile = Join-Path $extDstRoot $relFromExtensions
            $dstParent = Split-Path -Parent $dstFile
            if (-not (Test-Path $dstParent)) {
                New-Item -ItemType Directory -Force $dstParent | Out-Null
            }
            Copy-Item -Force $_.FullName $dstFile
        }
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $resourcesZip = Join-Path $OutFull "resources.zip"
    [System.IO.Compression.ZipFile]::CreateFromDirectory(
        $AppTemp,
        $resourcesZip,
        [System.IO.Compression.CompressionLevel]::Optimal,
        $false
    )
    $zipMiB = [math]::Round((Get-Item $resourcesZip).Length / 1MB, 2)
    $fileCount = (Get-ChildItem $AppTemp -Recurse -File).Count
    Write-Host "Packed $fileCount trimmed runtime files into resources.zip ($zipMiB MiB)"
} finally {
    Remove-Item -Recurse -Force $AppTemp -ErrorAction SilentlyContinue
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
