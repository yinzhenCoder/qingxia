param(
    [string]$Toolchain,
    [ValidatePattern('^[a-zA-Z0-9][a-zA-Z0-9._-]*\.exe$')]
    [string]$OutputName = 'QingXia.exe',
    [switch]$Offline
)

$ErrorActionPreference = 'Stop'
$cargoArgs = @()
$previousLinker = $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER
$previousFlags = $env:RUSTFLAGS
Push-Location -LiteralPath $PSScriptRoot

try {
    if ($Toolchain) {
        $cargoArgs += "+$Toolchain"
    }
    if ($Toolchain -like '*-windows-gnu') {
        $sysroot = rustc "+$Toolchain" --print sysroot
        if ($LASTEXITCODE -ne 0) { throw "Toolchain unavailable: $Toolchain" }
        $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = Join-Path $sysroot 'lib/rustlib/x86_64-pc-windows-gnu/bin/rust-lld.exe'
        $env:RUSTFLAGS = "$previousFlags -C linker-flavor=ld.lld -C link-self-contained=yes".Trim()
    }
    $cargoArgs += @('build', '--release', '--locked')
    if ($Offline) { $cargoArgs += '--offline' }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }

    if (-not ('ToolboxPackage' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;

public static class ToolboxPackage {
    private const int RT_ICON = 3;
    private const int RT_GROUP_ICON = 14;
    private const int RT_MANIFEST = 24;
    private const int APP_ICON_ID = 101;

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr BeginUpdateResource(string file, bool deleteExisting);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool UpdateResource(IntPtr handle, IntPtr type, IntPtr name,
        ushort language, byte[] data, uint size);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool EndUpdateResource(IntPtr handle, bool discard);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool MoveFileEx(string existing, string destination, uint flags);

    public static void Embed(string file, byte[] manifest, byte[] icon) {
        IntPtr handle = BeginUpdateResource(file, false);
        if (handle == IntPtr.Zero) throw new Win32Exception();
        try {
            SetResource(handle, RT_MANIFEST, 1, manifest);
            EmbedIcon(handle, icon);
        } catch {
            EndUpdateResource(handle, true);
            throw;
        }
        if (!EndUpdateResource(handle, false)) throw new Win32Exception();
    }

    private static void EmbedIcon(IntPtr handle, byte[] icon) {
        const int HeaderSize = 6;
        const int FileEntrySize = 16;
        const int GroupEntrySize = 14;
        if (icon.Length < HeaderSize ||
                BitConverter.ToUInt16(icon, 0) != 0 ||
                BitConverter.ToUInt16(icon, 2) != 1) {
            throw new InvalidDataException("Invalid ICO file header.");
        }
        int count = BitConverter.ToUInt16(icon, 4);
        int directoryEnd = HeaderSize + count * FileEntrySize;
        if (count == 0 || directoryEnd > icon.Length) {
            throw new InvalidDataException("Invalid ICO file directory.");
        }

        byte[] group = new byte[HeaderSize + count * GroupEntrySize];
        Buffer.BlockCopy(icon, 0, group, 0, HeaderSize);
        for (int index = 0; index < count; index++) {
            int entry = HeaderSize + index * FileEntrySize;
            uint size = BitConverter.ToUInt32(icon, entry + 8);
            uint offset = BitConverter.ToUInt32(icon, entry + 12);
            if (size == 0 || offset < directoryEnd || (ulong)offset + size > (ulong)icon.Length) {
                throw new InvalidDataException("Invalid ICO image data.");
            }

            byte[] image = new byte[(int)size];
            Buffer.BlockCopy(icon, (int)offset, image, 0, image.Length);
            int resourceId = index + 1;
            SetResource(handle, RT_ICON, resourceId, image);

            // The group entry replaces the ICO image offset with its resource ID.
            int groupEntry = HeaderSize + index * GroupEntrySize;
            Buffer.BlockCopy(icon, entry, group, groupEntry, 12);
            group[groupEntry + 12] = (byte)resourceId;
            group[groupEntry + 13] = (byte)(resourceId >> 8);
        }
        SetResource(handle, RT_GROUP_ICON, APP_ICON_ID, group);
    }

    private static void SetResource(IntPtr handle, int type, int id, byte[] data) {
        if (!UpdateResource(handle, new IntPtr(type), new IntPtr(id), 0, data, (uint)data.Length)) {
            throw new Win32Exception();
        }
    }

    public static void Publish(string staged, string destination) {
        const uint ReplaceExisting = 0x1;
        const uint WriteThrough = 0x8;
        if (!MoveFileEx(staged, destination, ReplaceExisting | WriteThrough)) {
            throw new Win32Exception();
        }
    }
}
'@
    }

    $dist = Join-Path $PSScriptRoot 'dist'
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    $destination = Join-Path $dist $OutputName
    $staged = Join-Path $dist ([Guid]::NewGuid().ToString('N') + '.exe')
    try {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'target/release/offline-toolbox.exe') -Destination $staged
        $manifest = [IO.File]::ReadAllBytes((Join-Path $PSScriptRoot 'app.manifest'))
        $icon = [IO.File]::ReadAllBytes((Join-Path $PSScriptRoot 'assets/qingxia.ico'))
        [ToolboxPackage]::Embed($staged, $manifest, $icon)
        [ToolboxPackage]::Publish($staged, $destination)
    } finally {
        if (Test-Path -LiteralPath $staged) { Remove-Item -LiteralPath $staged }
    }
    Get-Item -LiteralPath $destination | Select-Object FullName, Length
} finally {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = $previousLinker
    $env:RUSTFLAGS = $previousFlags
    Pop-Location
}
