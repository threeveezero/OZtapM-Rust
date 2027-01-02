@echo off
setlocal
cd /d "%~dp0"
where py >nul 2>&1
if errorlevel 1 goto python
py -3 -B "%~dp0manager\oztap_manager.py"
if errorlevel 1 goto failed
exit /b 0
:python
where python >nul 2>&1
if errorlevel 1 goto missing
python -B "%~dp0manager\oztap_manager.py"
if errorlevel 1 goto failed
exit /b 0
:missing
echo Install Python 3.11 or newer from https://www.python.org/downloads/windows/
echo Include Tcl/Tk and the Python launcher during installation.
pause
exit /b 1
:failed
echo.
echo Manager could not start or encountered an error. Read the message above.
echo Requires Python 3.11+ with Tcl/Tk. No pip packages are required.
pause
exit /b 1
