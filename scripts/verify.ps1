param(
  [switch]$Child,
  [switch]$Full,
  [string]$LogDir = '',
  [string]$Targets = 'auto',
  [int]$TailLines = 8
)

$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)

if (-not $LogDir) {
  $LogDir = Join-Path $env:TEMP ("opencode\notable-verify-" + $PID)
}

$allCommands = @(
  @{
    Name = 'frontend-test'
    Label = 'frontend test (bun run test)'
    WorkDir = $root
    File = 'bun'
    Args = @('run', 'test')
    Targets = @('frontend')
  },
  @{
    Name = 'frontend-build'
    Label = 'frontend build (bun run build)'
    WorkDir = $root
    File = 'bun'
    Args = @('run', 'build')
    Targets = @('frontend')
    FullOnly = $true
  },
  @{
    Name = 'client-test'
    Label = 'client cargo test'
    WorkDir = Join-Path $root 'src-tauri'
    File = 'cargo'
    Args = @('test')
    Targets = @('client')
  },
  @{
    Name = 'client-clippy'
    Label = 'client cargo clippy'
    WorkDir = Join-Path $root 'src-tauri'
    File = 'cargo'
    Args = @('clippy', '--all-targets', '--', '-D', 'warnings')
    Targets = @('client')
    FullOnly = $true
  },
  @{
    Name = 'server-test'
    Label = 'server cargo test'
    WorkDir = Join-Path $root 'server'
    File = 'cargo'
    Args = @('test')
    Targets = @('server')
  },
  @{
    Name = 'server-clippy'
    Label = 'server cargo clippy'
    WorkDir = Join-Path $root 'server'
    File = 'cargo'
    Args = @('clippy', '--all-targets', '--', '-D', 'warnings')
    Targets = @('server')
    FullOnly = $true
  }
)

function Resolve-Targets([string]$value) {
  if ($value.Trim().ToLowerInvariant() -eq 'auto') {
    $status = (& git -C $root status --porcelain 2>$null) -join "`n"
    $auto = @()
    if ($status -match '(^|\n)..?\s+(src/|index\.html|package\.json|vite\.config)') { $auto += 'frontend' }
    if ($status -match '(^|\n)..?\s+src-tauri/') { $auto += 'client' }
    if ($status -match '(^|\n)..?\s+server/') { $auto += 'server' }
    if (-not $auto.Count) { return @('frontend') }
    return $auto
  }
  $selected = @()
  foreach ($part in ($value -split ',')) {
    $item = $part.Trim().ToLowerInvariant()
    if (-not $item) { continue }
    if ($item -eq 'all') { return @('frontend', 'client', 'server') }
    if ($item -in @('frontend', 'client', 'server')) { $selected += $item }
  }
  if (-not $selected.Count) { return @('frontend') }
  return $selected
}

if (-not $Child) {
  $logDirPath = $LogDir
  if (Test-Path $logDirPath) {
    Get-ChildItem -LiteralPath $logDirPath -File -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
  } else {
    New-Item -ItemType Directory -Path $logDirPath -Force | Out-Null
  }
  $resultPath = Join-Path $logDirPath 'result.txt'
  Remove-Item -LiteralPath $resultPath -Force -ErrorAction SilentlyContinue

  $shell = (Get-Command pwsh -ErrorAction SilentlyContinue).Source
  if (-not $shell) { $shell = (Get-Command powershell.exe -ErrorAction Stop).Source }
  $quotedScript = '"' + $PSCommandPath + '"'
  $quotedLogDir = '"' + $logDirPath + '"'
  $argList = @(
    '-NoLogo',
    '-NoExit',
    '-ExecutionPolicy', 'Bypass',
    '-File', $quotedScript,
    '-Child',
    '-LogDir', $quotedLogDir,
    '-Targets', $Targets,
    '-TailLines', $TailLines
  )
  if ($Full) { $argList += '-Full' }
  $proc = Start-Process -FilePath $shell -ArgumentList $argList -PassThru
  $deadline = (Get-Date).AddMinutes(60)
  while (-not (Test-Path -LiteralPath $resultPath) -and -not $proc.HasExited -and (Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 500
  }
  if (Test-Path -LiteralPath $resultPath) {
    $result = Get-Content -LiteralPath $resultPath -Encoding UTF8
    $result | ForEach-Object { Write-Output $_ }
    $match = $result | Select-String -Pattern '^VERIFY_EXIT=(\d+)' | Select-Object -First 1
    if ($match) { exit [int]$match.Matches[0].Groups[1].Value }
    exit 0
  }
  if ($proc.HasExited) {
    Write-Output 'verify window closed before finishing.'
    exit 1
  }
  Write-Output 'verify timed out after 60 minutes.'
  exit 1
}

New-Item -ItemType Directory -Path $LogDir -Force | Out-Null
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}
try { $OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}

$selectedTargets = Resolve-Targets $Targets
$results = @()
$overallExit = 0

Write-Host ("Notable verify - targets: " + ($selectedTargets -join ', ') + $(if ($Full) { ' (full)' } else { ' (quick)' })) -ForegroundColor Cyan
Write-Host ("Root: " + $root)
Write-Host ("Logs: " + $LogDir)

foreach ($cmd in $allCommands) {
  $enabled = $false
  foreach ($t in $cmd.Targets) {
    if ($selectedTargets -contains $t) { $enabled = $true }
  }
  if ($cmd.FullOnly -and -not $Full) { $enabled = $false }
  if (-not $enabled) { continue }

  $logPath = Join-Path $LogDir ($cmd.Name + '.log')
  Write-Host ''
  Write-Host ('=== ' + $cmd.Label + ' ===') -ForegroundColor Cyan
  Write-Host ('> ' + $cmd.File + ' ' + ($cmd.Args -join ' '))
  $tail = New-Object System.Collections.Generic.List[string]
  $exitCode = 1
  $started = Get-Date

  Push-Location $cmd.WorkDir
  try {
    $global:LASTEXITCODE = 0
    & $cmd.File @($cmd.Args) 2>&1 | ForEach-Object {
      $text = if ($_ -is [System.Management.Automation.ErrorRecord]) {
        $_.ToString()
      } else {
        "$_"
      }
      Write-Host $text
      Add-Content -LiteralPath $logPath -Value $text -Encoding UTF8
      $tail.Add($text)
      if ($tail.Count -gt 400) { $tail.RemoveAt(0) }
    }
    $exitCode = if ($null -eq $LASTEXITCODE) { 0 } else { [int]$LASTEXITCODE }
  } catch {
    $message = $_.Exception.Message
    Write-Host $message -ForegroundColor Red
    Add-Content -LiteralPath $logPath -Value $message -Encoding UTF8
    $tail.Add($message)
    $exitCode = 1
  } finally {
    Pop-Location
  }

  $duration = [math]::Round(((Get-Date) - $started).TotalSeconds, 1)
  $status = if ($exitCode -eq 0) { 'OK' } else { 'FAIL' }
  if ($exitCode -ne 0) { $overallExit = 1 }
  $recent = @($tail | Where-Object { "$_".Trim().Length -gt 0 } | Select-Object -Last $TailLines)
  $results += [pscustomobject]@{
    Name = $cmd.Name
    Label = $cmd.Label
    ExitCode = $exitCode
    Duration = $duration
    Tail = $recent
  }
  $color = if ($exitCode -eq 0) { 'Green' } else { 'Red' }
  Write-Host ("[{0}] {1} ({2}s)" -f $status, $cmd.Label, $duration) -ForegroundColor $color
}

Write-Host ''
Write-Host '=== VERIFY SUMMARY ===' -ForegroundColor Cyan
$summaryLines = New-Object System.Collections.Generic.List[string]
$summaryLines.Add("VERIFY_EXIT=$overallExit")
foreach ($r in $results) {
  $status = if ($r.ExitCode -eq 0) { 'OK' } else { 'FAIL' }
  $line = "[{0}] {1} (exit {2}, {3}s)" -f $status, $r.Name, $r.ExitCode, $r.Duration
  Write-Host $line
  $summaryLines.Add($line)
  foreach ($t in $r.Tail) {
    Write-Host ("  " + $t)
    $summaryLines.Add("  " + $t)
  }
}
Write-Host ''
Write-Host 'Verify finished. This window stays open; you can close it manually.' -ForegroundColor Cyan
$summaryLines.Add('')
$summaryLines.Add('Verify finished.')

$resultPath = Join-Path $LogDir 'result.txt'
Set-Content -LiteralPath $resultPath -Value $summaryLines -Encoding UTF8
