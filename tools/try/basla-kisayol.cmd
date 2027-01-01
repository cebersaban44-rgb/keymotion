@echo off
rem The app to try out, beside the installed Keymotion (its own data).
chcp 65001 >nul
cd /d "%~dp0"
tasklist /FI "IMAGENAME eq keymotion.exe" 2>nul | find /I "keymotion.exe" >nul
if not errorlevel 1 (
  echo.
  echo Kurulu Keymotion açık. Önce ondan çıkın:
  echo saatin yanındaki Keymotion simgesine sağ tıklayın, Çık'ı seçin.
  echo Sonra bu dosyaya yeniden çift tıklayın.
  echo.
  pause
  exit /b 1
)
set KEYMOTION_WAY=kisayol
start "" "%~dp0keymotion-deneme.exe"
