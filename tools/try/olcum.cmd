@echo off
chcp 65001 >nul
cd /d "%~dp0"
title Keymotion ışık ölçümü
echo.
echo  Canlı ışık ölçümü: yaklaşık 4 dakika. Klavyeye hiçbir şey kaydedilmez.
echo.
echo  - Klavye kabloda olsun, arkadaki anahtar ortada (USB).
echo  - Önce bekleyeceğiniz bir bölüm var, sonra bir cümle yazacaksınız.
echo.
:acik
"%SystemRoot%\System32\tasklist.exe" /FI "IMAGENAME eq keymotion.exe" 2>nul | "%SystemRoot%\System32\find.exe" /I "keymotion.exe" >nul
if not errorlevel 1 (
  echo  Keymotion açık. Saatin yanındaki simgesine sağ tıklayıp Çık'ı seçin,
  echo  sonra burada bir tuşa basın.
  pause >nul
  echo.
  goto acik
)
echo  Başlamak için bir tuşa basın.
pause >nul
echo.
kb.exe live-pace --yes
if errorlevel 1 goto hata
echo.
kb.exe live-pace --typing --yes
if errorlevel 1 goto hata
echo.
echo  Hepsi bu kadar, teşekkürler. Sonuçlar bu klasörde.
echo  Klavye birkaç saniye içinde kendi ışığına döner. Keymotion'ı açabilirsiniz.
echo.
pause
exit /b 0
:hata
echo.
echo  Ölçüm yarıda kaldı. Yukarıdaki satır nedenini söylüyor.
echo  Klavyede hiçbir şey değişmedi; bu dosyaya yeniden çift tıklayabilirsiniz.
echo.
pause
exit /b 1
