# Makes the portable copy of Skyshot from the release build:
#   cargo build --release; powershell -File packaging\portable\make-portable.ps1
# Out: dist\Skyshot-portable.zip, with skyshot.exe, the folder "Skyshot data" beside it (a
# folder of that name beside the program is what makes a copy portable: src\config.rs,
# `portable`) and a README.txt. The folder holds a small README.txt of its own, because a zip
# keeps no empty folder.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\..\.."
$exe = "$root\target\release\skyshot.exe"
if (-not (Test-Path $exe)) { throw 'target\release\skyshot.exe is not there: run cargo build --release first.' }
$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value
# (the program built must be the version the zip is named for)
$built = (Get-Item $exe).VersionInfo.ProductVersion
if ($built -and -not $built.StartsWith($version)) { throw "target\release\skyshot.exe is $built, Cargo.toml says $version : build again." }

$stage = "$root\target\portable"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force "$stage\Skyshot data" | Out-Null
Copy-Item $exe $stage

@"
Skyshot $version, portable.
Keep skyshot.exe and the folder "Skyshot data" together, anywhere: a folder, a USB stick.
Everything Skyshot keeps (settings, clipboard history, screenshots, recordings) goes into "Skyshot data"; nothing is installed.
Starting with Windows and the right-click entry are off until you switch them on; those two are kept on the PC, not in the folder.
"@ | Set-Content "$stage\README.txt" -Encoding utf8

@"
Skyshot keeps its settings, its clipboard history, your screenshots and recordings in this folder.
While this folder sits beside skyshot.exe, Skyshot is portable. Delete the folder, and Skyshot keeps its settings in your Windows account again.
"@ | Set-Content "$stage\Skyshot data\README.txt" -Encoding utf8

New-Item -ItemType Directory -Force "$root\dist" | Out-Null
$zip = "$root\dist\Skyshot-portable.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path "$stage\skyshot.exe", "$stage\README.txt", "$stage\Skyshot data" -DestinationPath $zip -CompressionLevel Optimal
Write-Output "dist\Skyshot-portable.zip: Skyshot $version, $([math]::Round((Get-Item $zip).Length / 1MB, 2)) MB"
