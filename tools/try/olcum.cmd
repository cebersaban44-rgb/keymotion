@echo off
rem ASCII only: cmd.exe loses its place in a file with other letters.
rem What the screen says comes from kb.exe.
chcp 65001 >nul
cd /d "%~dp0"
title Keymotion
.\kb.exe live-pace --guided
if errorlevel 1 pause
