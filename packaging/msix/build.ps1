# Makes ffss's MSIX package for the Microsoft Store from a built
# ffss-app.exe: it puts the program, the manifest and the pictures of
# Assets/ in one folder, indexes the pictures (resources.pri, so that
# Windows picks the right size), and packs the folder with makeappx.
#
#   ./build.ps1 -Exe target/x86_64-pc-windows-msvc/dist/ffss-app.exe -Out dist/msix
#
# The identity comes from Partner Center, Product management > Product
# identity, once the name is reserved (see STORE.md). Without it the
# package gets a stand-in identity: it is fine for a test install, and the
# Store refuses it.
#
# The package is not signed: the Store signs what it takes. Signing for a
# test install outside the Store is in STORE.md.
#
# It needs the Windows SDK (makeappx.exe, makepri.exe), which GitHub's
# Windows runners have.
param(
    [Parameter(Mandatory)] [string] $Exe,
    [Parameter(Mandatory)] [string] $Out,
    [string] $IdentityName = $env:MSIX_IDENTITY_NAME,
    [string] $Publisher = $env:MSIX_PUBLISHER,
    [string] $PublisherDisplayName = $env:MSIX_PUBLISHER_DISPLAY_NAME
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$root = Resolve-Path "$here/../.."

if (-not $IdentityName) { $IdentityName = 'koziserek.ffss' }
if (-not $Publisher) { $Publisher = 'CN=koziserek' }
if (-not $PublisherDisplayName) { $PublisherDisplayName = 'koziserek' }

# The Store wants four numbers, none above 65535, the first not 0 and the
# last 0 (the Store's own). ffss's versions start with 0, so the first
# number is ffss's first plus one: 0.25.0 is 1.25.0.0, and a later 1.0.0
# would be 2.0.0.0, so that a package's version never goes down.
$cargo = Get-Content "$root/crates/ffss-app/Cargo.toml" -Raw
if ($cargo -notmatch '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"') {
    throw "No version found in crates/ffss-app/Cargo.toml."
}
$version = '{0}.{1}.{2}.0' -f ([int]$Matches[1] + 1), $Matches[2], $Matches[3]

# The newest SDK's tools.
$kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
$bin = Get-ChildItem $kits -Directory -Filter '10.*' |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Join-Path $_.FullName 'x64' } |
    Where-Object { Test-Path (Join-Path $_ 'makeappx.exe') } |
    Select-Object -First 1
if (-not $bin) { throw "makeappx.exe not found under $kits. Install the Windows SDK." }
$makeappx = Join-Path $bin 'makeappx.exe'
$makepri = Join-Path $bin 'makepri.exe'

$Out = [IO.Path]::GetFullPath($Out)
$stage = Join-Path $Out 'layout'
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory $stage | Out-Null

Copy-Item $Exe (Join-Path $stage 'ffss-app.exe')
Copy-Item "$here/Assets" (Join-Path $stage 'Assets') -Recurse
foreach ($file in 'README.md', 'LICENSE', 'LICENSE-MIT', 'LICENSE-APACHE') {
    Copy-Item "$root/$file" $stage
}

# XML-escaped, since a publisher such as "CN=A & B" is possible.
function Escaped([string] $text) { [Security.SecurityElement]::Escape($text) }
$manifest = Get-Content "$here/AppxManifest.xml" -Raw
$manifest = $manifest.Replace('@IDENTITY_NAME@', (Escaped $IdentityName))
$manifest = $manifest.Replace('@PUBLISHER_DISPLAY_NAME@', (Escaped $PublisherDisplayName))
$manifest = $manifest.Replace('@PUBLISHER@', (Escaped $Publisher))
$manifest = $manifest.Replace('@VERSION@', $version)
[IO.File]::WriteAllText((Join-Path $stage 'AppxManifest.xml'), $manifest, [Text.UTF8Encoding]::new($false))

# The index of the pictures by scale and size. Its settings stay outside
# the folder that is packed.
$priconfig = Join-Path $Out 'priconfig.xml'
& $makepri createconfig /cf $priconfig /dq en-US /pv 10.0.0 /o
if ($LASTEXITCODE) { throw "makepri createconfig failed ($LASTEXITCODE)." }
& $makepri new /pr $stage /cf $priconfig /mn (Join-Path $stage 'AppxManifest.xml') /of (Join-Path $stage 'resources.pri') /o
if ($LASTEXITCODE) { throw "makepri new failed ($LASTEXITCODE)." }

$msix = Join-Path $Out "ffss-$($version)-x64.msix"
& $makeappx pack /d $stage /p $msix /o
if ($LASTEXITCODE) { throw "makeappx pack failed ($LASTEXITCODE)." }
Write-Output "Made $msix, version $version, as $IdentityName by $Publisher."
