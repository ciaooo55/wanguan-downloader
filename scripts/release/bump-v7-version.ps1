[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^\d+\.\d+\.\d+$')]
    [string]$Version,
    [switch]$ReleaseReady
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$utf8 = [Text.UTF8Encoding]::new($false)

$pending = [ordered]@{}
Import-Module (Join-Path $PSScriptRoot 'V7VersionContract.psm1') -Force
[void](Assert-V7CandidateExeVersion -ExpectedVersion $Version -ExeProductVersion $Version)

function Read-Utf8([string]$RelativePath) {
    if ($pending.Contains($RelativePath)) { return $pending[$RelativePath] }
    [IO.File]::ReadAllText((Join-Path $repo $RelativePath), [Text.Encoding]::UTF8).Replace("`r`n", "`n")
}

function Write-Utf8([string]$RelativePath, [string]$Content) {
    $pending[$RelativePath] = $Content
}

function Replace-Required([string]$RelativePath, [string]$Pattern, [string]$Replacement, [int]$ExpectedCount = 1) {
    $content = Read-Utf8 $RelativePath
    $matches = [regex]::Matches($content, $Pattern)
    if ($matches.Count -ne $ExpectedCount) {
        throw "$RelativePath expected $ExpectedCount version match(es), found $($matches.Count): $Pattern"
    }
    Write-Utf8 $RelativePath ([regex]::Replace($content, $Pattern, $Replacement))
}

function Set-CargoLockLocalVersion([string]$RelativePath, [string]$PackageName) {
    $content = Read-Utf8 $RelativePath
    $escaped = [regex]::Escape($PackageName)
    $pattern = "(?ms)(\[\[package\]\]\r?\nname = `"$escaped`"\r?\nversion = `")\d+\.\d+\.\d+(`")"
    $matches = [regex]::Matches($content, $pattern)
    if ($matches.Count -ne 1) {
        throw "$RelativePath expected exactly one local package entry for $PackageName, found $($matches.Count)."
    }
    Write-Utf8 $RelativePath ([regex]::Replace($content, $pattern, ('${1}' + $Version + '${2}'), 1))
}

Replace-Required 'native_shell\Cargo.toml' '(?m)^version = "\d+\.\d+\.\d+"$' "version = `"$Version`""
Replace-Required 'native_ui\Cargo.toml' '(?m)^version = "\d+\.\d+\.\d+"$' "version = `"$Version`""
Replace-Required 'crates\protocol\Cargo.toml' '(?m)^version = "\d+\.\d+\.\d+"$' "version = `"$Version`""
Replace-Required 'crates\client\Cargo.toml' '(?m)^version = "\d+\.\d+\.\d+"$' "version = `"$Version`""
Replace-Required 'native_clients\Cargo.toml' '(?m)^version = "\d+\.\d+\.\d+"$' "version = `"$Version`""
Replace-Required 'extension\package.json' '(?m)^  "version": "\d+\.\d+\.\d+",$' "  `"version`": `"$Version`","

Set-CargoLockLocalVersion 'Cargo.lock' 'wanguan-native-shell'
Set-CargoLockLocalVersion 'Cargo.lock' 'wanguan-native-ui'
Set-CargoLockLocalVersion 'Cargo.lock' 'wanguan-protocol'
Set-CargoLockLocalVersion 'Cargo.lock' 'wanguan-client'
Set-CargoLockLocalVersion 'Cargo.lock' 'wanguan-native-clients'

$featurePath = 'config\release\feature-parity.json'
# Checks from the previous version cannot attest to a new candidate.
$evidencePath = 'docs\validation\current-evidence.json'
$evidence = Read-Utf8 $evidencePath | ConvertFrom-Json
if ($evidence.version -ne $Version) {
    $evidenceJson = @"
{
  "version": "$Version",
  "status": "unpublished",
  "checks": {}
}
"@.Replace("`r`n", "`n") + "`n"
    Write-Utf8 $evidencePath $evidenceJson
}
$releaseReadyLiteral = if ($ReleaseReady) { 'true' } else { 'false' }
$auditState = if ($ReleaseReady) {
    'v' + ($Version -replace '\.', '_') + '_release_ready'
} else {
    'v' + ($Version -replace '\.', '_') + '_iteration_in_progress'
}
# Update only the version-contract fields in place so both Windows PowerShell 5.1
# and PowerShell 7 preserve the canonical 2-space UTF-8 JSON formatting.
Replace-Required $featurePath '(?m)^  "product_version": "\d+\.\d+\.\d+",$' "  `"product_version`": `"$Version`","
Replace-Required $featurePath '(?m)^  "release_ready": (?:true|false),$' "  `"release_ready`": $releaseReadyLiteral,"
Replace-Required $featurePath '(?m)^  "audit_state": "[^"]+",$' "  `"audit_state`": `"$auditState`","
[void](Read-Utf8 $featurePath | ConvertFrom-Json)

foreach ($path in $pending.Keys) {
    [IO.File]::WriteAllText((Join-Path $repo $path), $pending[$path], $utf8)
}
Write-Host "Updated v7 product version and local Cargo lock entries to $Version (release_ready=$([bool]$ReleaseReady))."
