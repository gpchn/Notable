@echo off
setlocal EnableDelayedExpansion
where perl >nul 2>nul
if not errorlevel 1 (
  perl %*
  exit /b !errorlevel!
)
for %%P in (
  "D:\strawberry-perl\perl\bin\perl.exe"
  "C:\Strawberry\perl\bin\perl.exe"
  "%ProgramFiles%\Git\usr\bin\perl.exe"
  "%ProgramFiles(x86)%\Git\usr\bin\perl.exe"
  "D:\Git\usr\bin\perl.exe"
) do (
  if exist "%%~P" (
    "%%~P" %*
    exit /b !errorlevel!
  )
)
echo openssl-perl: perl not found, install Strawberry Perl or Git for Windows 1>&2
exit /b 1
