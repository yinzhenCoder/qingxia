param(
    [string]$Binary = (Join-Path $PSScriptRoot '../dist/QingXia.exe'),
    [string]$Tag,
    [string]$Notes = ''
)
$ErrorActionPreference = 'Stop'
$package = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '../Cargo.toml')
$match = [regex]::Match($package, '(?m)^version\s*=\s*"((?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))"\s*$')
if (!$match.Success) { throw 'Expected a stable x.y.z version in Cargo.toml.' }
$version = $match.Groups[1].Value
if ($Tag -and $Tag -cne "v$version") { throw "Release tag must be v$version." }
$file = Get-Item -LiteralPath $Binary -ErrorAction Stop
if ($file.Name -cne 'QingXia.exe') { throw 'The release asset must be named QingXia.exe.' }
if ($file.Length -le 0 -or $file.Length -gt 32MB) { throw 'Release asset size outside updater limits.' }
if ($Notes.Length -gt 600) { throw 'Keep release notes at or below 600 characters.' }
$downloadOrigin = if ($env:DOWNLOAD_ORIGIN) { $env:DOWNLOAD_ORIGIN.TrimEnd('/') } else { 'https://downloads.msfpswlai.cn' }
$originUri = [Uri]$downloadOrigin
if (!$originUri.IsAbsoluteUri -or $originUri.Scheme -cne 'https' -or $originUri.UserInfo -or $originUri.AbsolutePath -ne '/' -or $originUri.Query -or $originUri.Fragment) { throw 'Expected an HTTPS download origin without credentials or a path.' }
$digest = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
$manifest = [ordered]@{
    schemaVersion = 1
    product = 'qingxia'
    version = $version
    publishedAt = [DateTime]::UtcNow.ToString('o')
    size = $file.Length
    sha256 = $digest
    notes = $Notes
    assets = @(@{
        platform = 'windows'
        arch = 'x64'
        file = 'QingXia.exe'
        size = $file.Length
        sha256 = $digest
        url = "$downloadOrigin/qingxia/v$version/QingXia.exe"
    })
}
$path = Join-Path $file.DirectoryName 'latest.json'
[IO.File]::WriteAllText($path, ($manifest | ConvertTo-Json), (New-Object Text.UTF8Encoding($false)))
Get-Item -LiteralPath $path
