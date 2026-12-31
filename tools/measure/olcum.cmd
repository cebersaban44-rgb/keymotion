@echo off
rem Key action measurement (kb measure). Close Keymotion first.
chcp 65001 >nul
cd /d "%~dp0"
kb.exe measure --yes
echo.
pause
