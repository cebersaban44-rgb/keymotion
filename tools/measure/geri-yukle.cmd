@echo off
rem Puts the keys back after a measurement that did not get to its end.
chcp 65001 >nul
cd /d "%~dp0"
kb.exe measure-restore
echo.
pause
