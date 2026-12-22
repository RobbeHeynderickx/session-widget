# Run: powershell -NoProfile -ExecutionPolicy Bypass -File launcher\launch.test.ps1
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) "widget test $([char]0xE9) $PID"   # a space and an accent, on purpose
New-Item -ItemType Directory $root | Out-Null
$failed = 0

function Assert-Equal($name, $actual, $expected) {
  if ("$actual" -eq "$expected") { "ok   $name" } else { "FAIL $name`n  expected: $expected`n  actual:   $actual"; $script:failed++ }
}
function Invoke-Launch($homeDir, [string[]]$more) {
  $env:SESSION_WIDGET_HOME = $homeDir
  $out = powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\launch.ps1" @more
  @($out)[-1] | ConvertFrom-Json
}

try {
  # A stand-in app that writes down how it was started, or fails when told to.
  $fake = Join-Path $root 'fake.exe'
  Add-Type -OutputAssembly $fake -OutputType ConsoleApplication -TypeDefinition @'
using System; using System.IO;
class P { static int Main(string[] a) {
  File.AppendAllText(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "started.txt"), string.Join("|", a) + "\n");
  return a.Length > 1 && a[1].EndsWith("broken") ? 3 : 0; } }
'@
  $url = ([Uri]$fake).AbsoluteUri
  $sha = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([IO.File]::ReadAllBytes($fake))).Replace('-', '').ToLower()
  $good = '-Url', $url, '-Sha256', $sha, '-Version', '9.9.9'
  $config = Join-Path $root 'my config'

  $h = Join-Path $root 'home'
  Assert-Equal 'status before install' (Invoke-Launch $h ($good + '-Status')).installed 'False'
  Assert-Equal 'status installs nothing' (Test-Path -LiteralPath $h) 'False'

  $r = Invoke-Launch $h ($good + '-ConfigDir', $config)
  Assert-Equal 'first run' $r.text 'Widget installed and opened.'
  $log = Join-Path $h '9.9.9\started.txt'
  # The launcher waits one second at most; on a busy build machine the app can take longer to start.
  for ($i = 0; $i -lt 100 -and -not (Test-Path -LiteralPath $log); $i++) { Start-Sleep -Milliseconds 100 }
  Assert-Equal 'app gets the config folder in one piece' (Get-Content -LiteralPath $log -Encoding UTF8) "--config-dir|$config"
  Assert-Equal 'status after install' (Invoke-Launch $h ($good + '-Status')).installed 'True'
  Assert-Equal 'no download left over' @(Get-ChildItem -LiteralPath $h -File).Count 0

  $r = Invoke-Launch $h ($good + '-Add')
  Assert-Equal 'widget-add says what to do' $r.text 'Widget opened: click the chats you want back.'
  Assert-Equal 'widget-add leaves its sign for the card' (Test-Path -LiteralPath (Join-Path $h 'add')) 'True'

  $gone = '-Url', 'file:///C:/no/such/file.exe', '-Sha256', $sha, '-Version', '9.9.9'
  Assert-Equal 'second run downloads nothing' (Invoke-Launch $h $gone).text 'Widget opened.'
  # On a busy machine it can take the app more than the launcher's one second to die.
  for ($i = 0; $i -lt 5; $i++) { $r = Invoke-Launch $h ($good + '-ConfigDir', 'broken'); if (-not $r.ok) { break } }
  Assert-Equal 'an app that dies at once is reported' $r.ok 'False'

  $h = Join-Path $root 'bad'
  $r = Invoke-Launch $h @('-Url', $url, '-Sha256', ('0' * 64), '-Version', '9.9.9')
  Assert-Equal 'wrong hash is refused' "$($r.ok) $($r.text)" 'False Widget could not be opened: the download does not match its fingerprint.'
  Assert-Equal 'wrong hash leaves no file' @(Get-ChildItem -LiteralPath $h -Recurse -File).Count 0
  $r = Invoke-Launch $h @('-Url', 'file:///C:/no/such/file.exe', '-Sha256', $sha, '-Version', '9.9.9')
  Assert-Equal 'failed download is reported' "$($r.ok) $($r.text.StartsWith('Widget could not be opened: '))" 'False True'
} finally {
  Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}
if ($failed) { "$failed failed"; exit 1 }
'all passed'
