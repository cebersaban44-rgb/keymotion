@echo off
rem Removes what the app to try out left: its notification name and its data.
chcp 65001 >nul
tasklist /FI "IMAGENAME eq keymotion-deneme.exe" 2>nul | find /I "keymotion-deneme.exe" >nul
if not errorlevel 1 (
  echo.
  echo Deneme uygulaması açık. Önce ondan çıkın, sonra yeniden çift tıklayın.
  echo.
  pause
  exit /b 1
)
reg delete "HKCU\Software\Classes\AppUserModelId\dev.keymotion.deneme" /f >nul 2>&1
if exist "%APPDATA%\dev.keymotion.deneme" rmdir /s /q "%APPDATA%\dev.keymotion.deneme"
if exist "%LOCALAPPDATA%\dev.keymotion.deneme" rmdir /s /q "%LOCALAPPDATA%\dev.keymotion.deneme"
echo.
echo Denemenin bıraktıkları silindi. Bu klasörü de silebilirsiniz.
echo.
pause
