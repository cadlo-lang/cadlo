param(
    [Parameter(Mandatory)]
    [ValidateSet('linux-x64', 'windows-x64')]
    [string]$Platform,
    [Parameter(Mandatory)]
    [string]$Binary,
    [string]$OutputDirectory = 'target/distribution'
)

$ErrorActionPreference = 'Stop'
$repository = Split-Path -Parent $PSScriptRoot
$executable = (Resolve-Path -LiteralPath $Binary).Path
$versionLine = & $executable --version
if ($LASTEXITCODE -ne 0 -or $versionLine -cnotmatch '^cadlo ([0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.\-]+)?)$') {
    throw 'The binary did not report a Cadlo release version.'
}
$version = $Matches[1]
if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -cne "v$version") {
    throw "Tag $($env:GITHUB_REF_NAME) does not match the binary version v$version."
}

$bundle = "cadlo-$version-$Platform"
New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$distribution = (Resolve-Path -LiteralPath $OutputDirectory).Path
$stage = Join-Path $distribution ("pack-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage | Out-Null
$stage = (Resolve-Path -LiteralPath $stage).Path
if (-not $stage.StartsWith($distribution + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Staging directory escaped the distribution directory.'
}

try {
    $files = Join-Path $stage $bundle
    New-Item -ItemType Directory -Path (Join-Path $files 'examples') -Force | Out-Null
    $executableName = if ($Platform -eq 'windows-x64') { 'cadlo.exe' } else { 'cadlo' }
    $packagedExecutable = Join-Path $files $executableName
    Copy-Item -LiteralPath $executable -Destination $packagedExecutable
    Copy-Item -LiteralPath (Join-Path $repository 'LICENSE') -Destination $files
    Copy-Item -LiteralPath (Join-Path $repository 'docs/getting-started.md') -Destination (Join-Path $files 'GETTING-STARTED.md')
    foreach ($example in Get-ChildItem -LiteralPath (Join-Path $repository 'examples') -Directory) {
        Copy-Item -LiteralPath $example.FullName -Destination (Join-Path $files 'examples') -Recurse
    }

    if ($Platform -eq 'windows-x64') {
        $archive = Join-Path $distribution "$bundle.zip"
        Compress-Archive -LiteralPath $files -DestinationPath $archive -Force
    } else {
        $archive = Join-Path $distribution "$bundle.tar.gz"
        chmod +x $packagedExecutable
        if ($LASTEXITCODE -ne 0) { throw 'Could not make the packaged Linux binary executable.' }
        tar -C $stage -czf $archive $bundle
        if ($LASTEXITCODE -ne 0) { throw 'Could not create the Linux release archive.' }
    }
    $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $(Split-Path -Leaf $archive)" | Set-Content -LiteralPath "$archive.sha256" -Encoding ASCII
    Write-Output $archive
} finally {
    Remove-Item -LiteralPath $stage -Recurse
}
