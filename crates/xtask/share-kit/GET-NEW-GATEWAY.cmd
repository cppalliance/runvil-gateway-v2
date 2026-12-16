@echo off
rem One double-click file: downloads the newest new Gateway (the Runvil
rem Gateway Share Kit's zip, from a shared Google Drive link) and swaps it in
rem place of Runvil's own, or switches back to Runvil's own. It never ends a
rem program: if Runvil's Gateway still runs it stops and says so. The
rem download is checked before Runvil's folder is touched, and its temporary
rem folder is always removed. The address below is filled in by
rem "cargo xtask get-file". To try it out, SWAP_TEST_INSTALL, SWAP_TEST_HOME,
rem SWAP_TEST_LINK (a stand-in web server), SWAP_TEST_TIMEOUT (seconds) and
rem SWAP_TEST_CHOICE (S or B) replace the real folders, address, time limit
rem and question.
setlocal EnableExtensions
rem Clear PSModulePath so a PowerShell 7 parent (such as pwsh) cannot put PS 7
rem modules ahead of Windows PowerShell 5.1's Expand-Archive and Get-FileHash.
set "PSModulePath="
set "INSTALL=%LOCALAPPDATA%\Runvil"
set "HOMEDIR=%USERPROFILE%"
set "LINK=@@DOWNLOAD_ADDRESS@@"
set "GET_TIMEOUT=600"
if defined SWAP_TEST_INSTALL set "INSTALL=%SWAP_TEST_INSTALL%"
if defined SWAP_TEST_HOME set "HOMEDIR=%SWAP_TEST_HOME%"
if defined SWAP_TEST_LINK set "LINK=%SWAP_TEST_LINK%"
if defined SWAP_TEST_TIMEOUT set "GET_TIMEOUT=%SWAP_TEST_TIMEOUT%"
set "OLD=%INSTALL%\runvil-gateway.exe"
set "KEPT=%INSTALL%\runvil-gateway.exe.original"
setlocal EnableDelayedExpansion

echo.
echo Get the new Gateway
echo ===================
echo.
if "!LINK:~0,2!"=="@@" (
  echo This file has no download address yet. It is made with cargo xtask get-file.
  goto :end
)
if not exist "%OLD%" (
  echo Runvil is not installed: !OLD! is not there.
  echo Nothing was changed.
  goto :end
)
call :installed_running
if defined NOPS goto :no_powershell
if not defined RUNNING goto :not_running
echo The Gateway in Runvil's folder is still running ^(or its file is in
echo use^). Quit it from the
echo Runvil tray icon ^(right-click it, then Quit^), close Workshop, then try
echo again.
goto :end
:not_running
set "CHK=%OLD%"
call :has_mark
if defined MARKED (echo In use now: the new Gateway.) else (echo In use now: Runvil's own Gateway.)
echo.
echo   S = download and swap in the newest new Gateway
echo   B = switch back to Runvil's own Gateway
echo   Q = quit, change nothing
if defined SWAP_TEST_CHOICE (
  set "PICK=%SWAP_TEST_CHOICE%"
  goto :picked
)
choice /C SBQ /N /M "Your choice (S, B or Q): "
set "PICK=S"
if errorlevel 2 set "PICK=B"
if errorlevel 3 set "PICK=Q"
:picked
if /i "!PICK!"=="B" goto :switch_back
if /i "!PICK!"=="S" goto :get
echo Nothing was changed.
goto :end

:no_powershell
echo Windows PowerShell could not be started, so this file cannot work here.
echo Nothing was changed.
goto :end

:switch_back
if not exist "%KEPT%" (
  echo There is no runvil-gateway.exe.original in !INSTALL!, so nothing to put back.
  goto :end
)
if defined MARKED goto :go_back
echo Runvil's own Gateway is already in use ^(it was updated since the swap^).
echo Nothing was changed.
goto :end
:go_back
del "%OLD%" || (echo Could not remove the new Gateway. Nothing changed. & goto :end)
ren "%KEPT%" runvil-gateway.exe || (echo Could not rename runvil-gateway.exe.original back. & goto :end)
echo Done: Runvil's own Gateway is back. Start Workshop to use it.
echo Your .runvil folder is as the new Gateway left it; a backup made by the
echo swap is in your user folder as .runvil-backup-^<date^>.
goto :end

:get
set "WORK=%TEMP%\runvil-gateway-get-%RANDOM%%RANDOM%"
mkdir "%WORK%" || (
  echo Could not make a temporary folder in !TEMP!. Nothing was changed.
  goto :end
)
call :download
if not defined FAILED call :put_in
rmdir /s /q "%WORK%"
goto :end

:download
rem Downloads and unpacks the zip into WORK, and checks it. Sets FAILED, with
rem a plain message, when anything is wrong; Runvil's folder is not touched.
set "FAILED=1"
set "ZIP=%WORK%\kit.zip"
set "KIT=%WORK%\kit"
echo.
echo Downloading the new Gateway. This can take a minute ...
rem The time limit (GET_TIMEOUT seconds) covers the whole download; the
rem first answer must come within 120 seconds.
powershell -NoProfile -Command "try { [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; $sw = [Diagnostics.Stopwatch]::StartNew(); $t = [int]$env:GET_TIMEOUT; $q = [Net.HttpWebRequest]::Create($env:LINK); $q.Timeout = [Math]::Min(120, $t) * 1000; $r = $q.GetResponse(); $s = $r.GetResponseStream(); $o = [IO.File]::Create($env:ZIP); $buf = New-Object byte[] 65536; while ($true) { $left = $t * 1000 - $sw.ElapsedMilliseconds; if ($left -le 0) { exit 4 }; $s.ReadTimeout = [int]$left; $n = $s.Read($buf, 0, $buf.Length); if ($n -le 0) { break }; $o.Write($buf, 0, $n) }; $o.Close(); $r.Close(); $f = [IO.File]::OpenRead($env:ZIP); $x = $f.ReadByte(); $y = $f.ReadByte(); $f.Close(); if ($x -ne 80 -or $y -ne 75) { exit 3 }; exit 0 } catch { if ($_.Exception.Status -eq 'Timeout' -or $sw.ElapsedMilliseconds -ge $t * 1000 - 500) { exit 4 }; exit 2 }"
if errorlevel 9009 (
  echo Windows PowerShell could not be started. Nothing in Runvil was changed.
  exit /b 1
)
if errorlevel 5 (
  echo Could not download the new Gateway: Windows PowerShell failed unexpectedly.
  echo Nothing in Runvil was changed.
  exit /b 1
)
if errorlevel 4 (
  echo The download was too slow: no answer in !GET_TIMEOUT! seconds. Try again later.
  echo Nothing in Runvil was changed.
  exit /b 1
)
if errorlevel 3 (
  echo The link did not lead to the file; a web page came back instead. The
  echo file must be shared with "Anyone with the link". Ask whoever sent you
  echo this file.
  echo Nothing in Runvil was changed.
  exit /b 1
)
if errorlevel 1 (
  echo Could not download the new Gateway. Check your internet connection and try
  echo again. If it keeps failing, the file may no longer be shared; ask whoever
  echo sent you this file.
  echo Nothing in Runvil was changed.
  exit /b 1
)
powershell -NoProfile -Command "try { Expand-Archive -LiteralPath $env:ZIP -DestinationPath $env:KIT -Force -ErrorAction Stop; exit 0 } catch { exit 1 }"
if errorlevel 1 (
  echo The download could not be unpacked, so it is not the right file or it was
  echo cut off. Try again.
  echo Nothing in Runvil was changed.
  exit /b 1
)
set "CHK=%KIT%\runvil-gateway.exe"
call :has_mark
if defined MARKED goto :marked
echo The check failed: the download has no new Gateway in it ^(no runvil-gateway.exe
echo with the new Gateway's mark^). Nothing in Runvil was changed.
exit /b 1
:marked
powershell -NoProfile -Command "try { $l = Get-Content -LiteralPath (Join-Path $env:KIT 'SHA256SUMS.txt') -ErrorAction Stop | Where-Object { $_ -match 'runvil-gateway\.exe\s*$' } | Select-Object -First 1; $h = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $env:KIT 'runvil-gateway.exe') -ErrorAction Stop).Hash; if ($l -and ($l.Split(' ')[0] -ieq $h)) { exit 0 } else { exit 1 } } catch { exit 1 }"
if errorlevel 1 (
  echo The check failed: the downloaded runvil-gateway.exe does not match its
  echo checksum in SHA256SUMS.txt, so it was damaged or cut off. Try again.
  echo Nothing in Runvil was changed.
  exit /b 1
)
set "FAILED="
exit /b 0

:put_in
rem Swaps the checked new Gateway in, as the Share Kit's SWAP-IN-NEW-GATEWAY.cmd.
rem The Gateway could have been started during the download: check again.
call :installed_running
if defined RUNNING (
  echo Runvil's Gateway is still running ^(or its file is in use^) now. Quit it
  echo from the Runvil tray icon, close Workshop, then run this file again.
  echo Nothing in Runvil was changed.
  exit /b 1
)
set "NEW=%KIT%\runvil-gateway.exe"
if not exist "%HOMEDIR%\.runvil\" goto :swap
choice /C YN /M "Back up your .runvil folder first (recommended)"
if errorlevel 2 goto :swap
call :backup
if not defined BACKED_UP exit /b 1
:swap
set "CHK=%OLD%"
call :has_mark
if defined MARKED goto :copy
if not exist "%KEPT%" goto :keep
rem Runvil's own Gateway was updated since the last swap: it replaces the kept
rem one, and the old kept one stays until the rename has worked.
ren "%KEPT%" runvil-gateway.exe.previous || (echo Could not keep Runvil's updated Gateway. Nothing changed. & exit /b 1)
ren "%OLD%" runvil-gateway.exe.original || (ren "%INSTALL%\runvil-gateway.exe.previous" runvil-gateway.exe.original & echo Could not keep Runvil's updated Gateway. Nothing changed. & exit /b 1)
del "%INSTALL%\runvil-gateway.exe.previous"
echo Kept Runvil's updated Gateway as runvil-gateway.exe.original.
goto :copy
:keep
ren "%OLD%" runvil-gateway.exe.original || (echo Could not keep Runvil's own Gateway. Nothing changed. & exit /b 1)
echo Kept Runvil's own Gateway as runvil-gateway.exe.original.
:copy
copy /Y "%NEW%" "%OLD%" >nul || (echo Could not copy the new Gateway in. Run this file again and choose B to put Runvil's own back. & exit /b 1)
echo Done: the new Gateway is in place. Start Workshop to use it.
echo To go back, quit Runvil from the tray icon and double-click this file
echo again, then choose B.
exit /b 0

:backup
for /f %%T in ('powershell -NoProfile -Command "Get-Date -Format yyyyMMdd-HHmm"') do set "STAMP=%%T"
set "BACKUP=%HOMEDIR%\.runvil-backup-%STAMP%"
echo Copying !HOMEDIR!\.runvil to !BACKUP!
echo (settings and records; downloaded models are left out, they can be many GB) ...
robocopy "%HOMEDIR%\.runvil" "%BACKUP%" /E /COPY:DAT /R:1 /W:1 /XD models /XF *.gguf *.part /NFL /NDL /NJH /NJS /NP >nul
if errorlevel 8 (
  echo The backup did not finish. Nothing else was changed.
  exit /b 0
)
echo Backed up to !BACKUP!.
set "BACKED_UP=1"
exit /b 0

:installed_running
rem Sets RUNNING while Runvil's runvil-gateway.exe (OLD) is running: a
rem running program's file cannot be opened for writing, however its path
rem is written. If the file cannot be checked at all, it counts as running.
set "RUNNING="
set "NOPS="
powershell -NoProfile -Command "try { if (Test-Path -LiteralPath $env:OLD) { [IO.File]::Open($env:OLD, 'Open', 'ReadWrite', 'None').Close() }; exit 0 } catch { exit 1 }"
if errorlevel 9009 set "NOPS=1"
if errorlevel 1 set "RUNNING=1"
exit /b 0

:has_mark
rem Sets MARKED when the file CHK carries the new Gateway's mark text (read as
rem a file, never run): without it, it is Runvil's own, perhaps updated since
rem the swap.
set "MARKED="
if exist "%CHK%" findstr /m /c:"runvil-gateway-v2 swap mark 5f0c9e2a-8b14-4d6e-a3c7-91d2e6b04f38" "%CHK%" >nul && set "MARKED=1"
exit /b 0

:end
echo.
if not defined SWAP_TEST_INSTALL pause
endlocal
