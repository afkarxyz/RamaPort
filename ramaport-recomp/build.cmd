@echo off
setlocal
set "PATH=C:\msys64\clang64\bin;%PATH%"
set "CMAKE=C:\msys64\clang64\bin\cmake.exe"
set "NINJA=C:\msys64\clang64\bin\ninja.exe"
for /f "delims=" %%P in ('where python') do if not defined PYTHON set "PYTHON=%%P"

if exist "%~dp0build" rmdir /s /q "%~dp0build"

"%CMAKE%" -S "%~dp0." -B "%~dp0build" -G Ninja ^
  -DCMAKE_MAKE_PROGRAM="%NINJA%" ^
  -DCMAKE_C_COMPILER=clang ^
  -DCMAKE_CXX_COMPILER=clang++ ^
  -DCMAKE_BUILD_TYPE=Release ^
  -DPS3RECOMP_DIR="%~dp0..\ps3recomp" ^
  -DPython3_EXECUTABLE="%PYTHON%"
if errorlevel 1 exit /b %errorlevel%

"%CMAKE%" --build "%~dp0build" --parallel 8
exit /b %errorlevel%
