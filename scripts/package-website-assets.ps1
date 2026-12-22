param(
    [Parameter(Mandatory)]
    [string]$Binary,
    [string]$SourceDirectory = (Split-Path -Parent $PSScriptRoot),
    [string]$OutputDirectory = 'target/distribution'
)

$ErrorActionPreference = 'Stop'
$executable = (Resolve-Path -LiteralPath $Binary).Path
$source = (Resolve-Path -LiteralPath $SourceDirectory).Path
$versionLine = & $executable --version
if ($LASTEXITCODE -ne 0 -or $versionLine -cnotmatch '^cadlo ([0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.\-]+)?)$') {
    throw 'The binary did not report a Cadlo release version.'
}
$version = $Matches[1]
if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -cne "v$version") {
    throw 'The compiler version does not match the release tag.'
}

New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$distribution = (Resolve-Path -LiteralPath $OutputDirectory).Path
$stage = Join-Path $distribution ("website-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage | Out-Null
$stage = (Resolve-Path -LiteralPath $stage).Path
if (-not $stage.StartsWith($distribution + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Website staging directory escaped the distribution directory.'
}

function Invoke-Cadlo {
    param([string[]]$Arguments)
    $result = & $executable @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Cadlo command failed: $($Arguments -join ' ')" }
    return $result
}

Push-Location -LiteralPath $source
try {
    $controller = 'examples/closed-loop/ThermalController.cadlo'
    $thermal = 'examples/closed-loop/thermal.cadlo'
    $drive = 'examples/bldc/current_control.cadlo'
    Invoke-Cadlo -Arguments @('check', $controller, '--controller') | Write-Host
    Invoke-Cadlo -Arguments @('test', $thermal) | Write-Host
    Invoke-Cadlo -Arguments @('test', $drive) | Write-Host

    $controllerSource = Get-Content -LiteralPath $controller -Raw
    if ($controllerSource -notmatch '\bexport\s+(?:block\s+\w+\s*:\s*)?Controller\s+every\s+([^\r\n}]+)') {
        throw 'Thermal controller sample period not found.'
    }
    $samplePeriod = $Matches[1].Trim()
    $traceLines = @(Invoke-Cadlo -Arguments @('run', $thermal))
    $rows = @($traceLines | ConvertFrom-Csv)
    if ($rows.Count -eq 0 -or $null -eq $rows[-1].next_temperature_c) {
        throw 'The thermal simulation did not produce the expected temperature trace.'
    }
    $finalTemperature = [double]::Parse($rows[-1].next_temperature_c, [Globalization.CultureInfo]::InvariantCulture)
    if (-not [double]::IsFinite($finalTemperature)) { throw 'The final temperature is not finite.' }
    $csv = ($traceLines -join "`n") + "`n"
    $tracePath = Join-Path $stage 'thermal.csv'
    $diagramPath = Join-Path $stage 'controller.svg'
    $plotPath = Join-Path $stage 'thermal-response.svg'
    $driveTest = 'drive starts a free shaft and holds 600 rpm'
    [IO.File]::WriteAllText($tracePath, $csv)
    Invoke-Cadlo -Arguments @('diagram', $controller, '--output', $diagramPath) | Write-Host
    Invoke-Cadlo -Arguments @('plot', $tracePath, '--series', 'temperature_c', '--output', $plotPath) | Write-Host
    $driveViews = (Invoke-Cadlo -Arguments @('diagram', $drive, '--test', $driveTest, '--json') -join "`n") | ConvertFrom-Json
    $driveBlocks = $driveViews.views | Where-Object { $_.kind -eq 'blocks' } | Select-Object -First 1
    $driveStatechart = $driveViews.views | Where-Object { $_.kind -eq 'states' -and $_.name -eq "$driveTest.drive" } | Select-Object -First 1
    if (-not $driveBlocks.svg -or -not $driveStatechart.svg) {
        throw 'The Drive block test did not produce both a block diagram and its statechart.'
    }

    $bundle = [ordered]@{
        schemaVersion = 1
        tag = "v$version"
        thermal = [ordered]@{
            source = $controllerSource
            samplePeriod = $samplePeriod
            samples = $rows.Count
            finalTemperature = $finalTemperature
            csv = $csv
            diagramSvg = Get-Content -LiteralPath $diagramPath -Raw
            plotSvg = Get-Content -LiteralPath $plotPath -Raw
        }
        motor = [ordered]@{
            source = Get-Content -LiteralPath $drive -Raw
            testName = $driveTest
            blockDiagramSvg = $driveBlocks.svg
            diagramSvg = $driveStatechart.svg
        }
    }
    $bundlePath = Join-Path $distribution "cadlo-$version-website.json"
    $bundle | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $bundlePath -Encoding utf8NoBOM
    $hash = (Get-FileHash -LiteralPath $bundlePath -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $(Split-Path -Leaf $bundlePath)" | Set-Content -LiteralPath "$bundlePath.sha256" -Encoding ASCII
    Write-Output $bundlePath
} finally {
    Pop-Location
    Remove-Item -LiteralPath $stage -Recurse
}
