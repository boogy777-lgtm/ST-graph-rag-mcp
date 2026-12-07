@echo off
python "%~dp0scripts\build-rust.py" --init-submodules %*
exit /b %errorlevel%
