# Runs in the inbox Windows PowerShell after the user accepts an update.
# Paths are carried as environment values and are never parsed as commands.
$ErrorActionPreference = 'Stop'
$target = $env:QX_UPDATE_TARGET
$staged = $env:QX_UPDATE_STAGED
$backup = $staged + '.previous'
$started = $false
$installed = $false
$guard = $null
$previousProcess = $null
$newProcess = $null
$ready = $null
function Start-Toolbox {
    $info = New-Object System.Diagnostics.ProcessStartInfo
    $info.FileName = $target
    $info.WorkingDirectory = [IO.Path]::GetDirectoryName($target)
    $info.UseShellExecute = $false
    [Diagnostics.Process]::Start($info)
}
function Get-Sha256($stream) {
    $hash = [Security.Cryptography.SHA256]::Create()
    try { [BitConverter]::ToString($hash.ComputeHash($stream)).Replace('-', '') }
    finally { $hash.Dispose() }
}
function Show-UpdateError($message) {
    $popup = New-Object -ComObject WScript.Shell
    $null = $popup.Popup(('更新未完成。' + [Environment]::NewLine + $message), 0, '轻匣', 16)
}
try {
    $previousProcess = [Diagnostics.Process]::GetProcessById([int]$env:QX_UPDATE_PID)
    $ready = [Threading.EventWaitHandle]::OpenExisting($env:QX_UPDATE_EVENT)
    # Keep the staged bytes read-only until the original process has exited.
    $guard = [IO.File]::Open($staged, 'Open', 'Read', 'Read, Delete')
    $digest = Get-Sha256 $guard
    if ($digest -ne $env:QX_UPDATE_SHA) { throw 'The downloaded file changed.' }
    $null = $ready.Set()
    $started = $true
    if (!$previousProcess.WaitForExit(30000)) { throw 'The running toolbox did not exit.' }
    $original = [IO.File]::OpenRead($target)
    try { $oldDigest = Get-Sha256 $original } finally { $original.Dispose() }
    if ($oldDigest -ne $env:QX_UPDATE_PREVIOUS) {
        throw 'The installed file changed during the update.'
    }
    $guard.Dispose()
    $guard = $null
    [IO.File]::Replace($staged, $target, $backup)
    $installed = $true
    # ReplaceFile requires the previous handle to close. Reopen the final path
    # without write/delete sharing and verify exactly the image we launch.
    $guard = [IO.File]::OpenRead($target)
    if ((Get-Sha256 $guard) -ne $env:QX_UPDATE_SHA) { throw 'The installed file failed verification.' }
    $newProcess = Start-Toolbox
    $guard.Dispose()
    $guard = $null
    if ($newProcess.WaitForExit(2000) -and $newProcess.ExitCode -ne 0) {
        $newProcess = $null
        throw 'The new toolbox failed to start.'
    }
    try { [IO.File]::Delete($backup) } catch { }
} catch {
    $reason = $_.Exception.Message
    if ($guard) { $guard.Dispose(); $guard = $null }
    if ($installed -and !$newProcess -and [IO.File]::Exists($backup)) {
        try {
            [IO.File]::Replace($backup, $target, $staged)
            $null = Start-Toolbox
        } catch { $reason += [Environment]::NewLine + $_.Exception.Message }
    }
    elseif ($started -and !$installed -and $previousProcess.HasExited -and [IO.File]::Exists($target)) {
        try { $null = Start-Toolbox } catch { }
    }
    if ($started) {
        Show-UpdateError $reason
    }
    exit 1
} finally {
    if ($guard) { $guard.Dispose() }
    if ($previousProcess) { $previousProcess.Dispose() }
    if ($ready) { $ready.Dispose() }
    if ([IO.File]::Exists($staged)) { [IO.File]::Delete($staged) }
}
