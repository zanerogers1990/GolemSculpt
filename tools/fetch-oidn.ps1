# Puts Intel Open Image Denoise (Apache 2.0) beside a built sculpt.exe, in an
# `oidn` folder, for the Best Denoiser switch on the Render Picture card
# (src/render/oidn.rs). Downloads Intel's own Windows release from GitHub,
# checks it against the checksum Intel published, and copies its libraries
# and licences. The app works without it, with its built-in denoiser.
#
#   tools\fetch-oidn.ps1 -Exe D:\path\to\sculpt.exe [-Zip already-downloaded.zip]

param(
    [Parameter(Mandatory)] [string] $Exe,
    [string] $Zip
)
$ErrorActionPreference = 'Stop'

$version = '2.5.1'
$name = "oidn-$version.x64.windows"
$sha256 = 'f11f91bc072a5e3a564515724cb72ab8fcfbc445c84a84c197ff9b16cc01396f'
$url = "https://github.com/RenderKit/oidn/releases/download/v$version/$name.zip"

$work = Join-Path ([IO.Path]::GetTempPath()) "sculpt-oidn-$version"
New-Item -ItemType Directory -Force $work | Out-Null
if (-not $Zip) {
    $Zip = Join-Path $work "$name.zip"
    if (-not (Test-Path $Zip)) {
        Write-Host "Downloading $url"
        Invoke-WebRequest -Uri $url -OutFile $Zip -UseBasicParsing
    }
}
$got = (Get-FileHash -Algorithm SHA256 $Zip).Hash.ToLower()
if ($got -ne $sha256) {
    throw "$Zip is not Intel's release (SHA-256 $got, expected $sha256)"
}

$unpacked = Join-Path $work 'x'
if (Test-Path $unpacked) { Remove-Item -Recurse -Force $unpacked }
Expand-Archive -Path $Zip -DestinationPath $unpacked
$from = Join-Path $unpacked $name

$into = Join-Path (Split-Path -Parent (Resolve-Path $Exe)) 'oidn'
New-Item -ItemType Directory -Force $into | Out-Null
Copy-Item (Join-Path $from 'bin\*.dll') $into -Force
foreach ($doc in 'LICENSE.txt', 'third-party-programs.txt', 'third-party-programs-oneTBB.txt', 'third-party-programs-DPCPP.txt') {
    Copy-Item (Join-Path $from "doc\$doc") $into -Force
}
Remove-Item -Recurse -Force $unpacked
Write-Host "Intel Open Image Denoise $version is in $into"
