# Downloads the widget once, checks it, and starts it so that it outlives the session.
# The last line on stdout is JSON: {"installed"} with -Status, else {"ok","text"}.
param(
  [Parameter(Mandatory)][string]$Url,
  [Parameter(Mandatory)][string]$Sha256,
  [Parameter(Mandatory)][string]$Version,
  [string]$ConfigDir,
  [switch]$Status,
  [switch]$Add
)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false

# Not %APPDATA%: the Claude desktop app has a private view of that folder.
$base = if ($env:SESSION_WIDGET_HOME) { $env:SESSION_WIDGET_HOME } else { Join-Path $HOME '.session-widget' }
$app = Join-Path $base "$Version\session-widget.exe"
$installed = Test-Path -LiteralPath $app
if ($Status) { @{ installed = $installed } | ConvertTo-Json -Compress; exit }

$download = $null
try {
  if (-not $installed) {
    New-Item -ItemType Directory -Force (Split-Path $app) | Out-Null
    $download = Join-Path $base "download-$([Guid]::NewGuid()).tmp"
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    (New-Object Net.WebClient).DownloadFile($Url, $download)
    $bytes = [IO.File]::ReadAllBytes($download)
    $hash = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes)).Replace('-', '')
    if ($hash -ne $Sha256) { throw 'the download does not match its fingerprint.' }
    # Another /widget may have put it there meanwhile; either copy is the checked one.
    try { [IO.File]::Move($download, $app) } catch { if (-not (Test-Path -LiteralPath $app)) { throw } }
  }

  # The card looks for this, also when it is open already.
  if ($Add) { New-Item -ItemType File -Force (Join-Path $base 'add') | Out-Null }
  $start = @{ FilePath = $app; WorkingDirectory = $base; PassThru = $true }
  if ($ConfigDir) { $start.ArgumentList = '--config-dir', "`"$($ConfigDir.TrimEnd('\'))`"" }
  $process = Start-Process @start
  $null = $process.Handle   # without this, ExitCode stays empty
  if ($process.WaitForExit(1000) -and $process.ExitCode -ne 0) { throw "it stopped right away (code $($process.ExitCode))." }

  $text = if ($installed) { 'Widget opened.' } else { 'Widget installed and opened.' }
  if ($Add) { $text = 'Widget opened: click the chats you want back.' }
  $result = @{ ok = $true; text = $text }
} catch {
  $reason = $_.Exception
  while ($reason.InnerException) { $reason = $reason.InnerException }
  $result = @{ ok = $false; text = "Widget could not be opened: $($reason.Message)" }
} finally {
  if ($download) { Remove-Item -LiteralPath $download -Force -ErrorAction SilentlyContinue }
}
$result | ConvertTo-Json -Compress
