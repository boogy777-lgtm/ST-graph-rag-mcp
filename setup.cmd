@echo off
python "%~dp0scripts\build-rust.py" %*
exit /b %errorlevel%
