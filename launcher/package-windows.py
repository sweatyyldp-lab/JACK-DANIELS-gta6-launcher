from pathlib import Path
import tempfile, zipfile, subprocess, re, os, shutil, hashlib

repo = Path(__file__).resolve().parent.parent
work = Path(tempfile.mkdtemp(prefix="package-windows-", dir=repo / "launcher"))
payload = work / "payload"
payload.mkdir()
shutil.copy2(repo / "launcher/src-tauri/target/release/JACK'DANIELS.exe", payload / "JACK'DANIELS.exe")
shutil.copy2(repo / "target/release/jackdaniels.exe", payload / "JACK'DANIELS-core.exe")
shaders = payload / "shader-replace"
shaders.mkdir()
pattern = re.compile(r"^[0-9a-f]{16}\.(compute|pixel|vertex|mesh)\.(dxil|views|interface|cbvs|srvs|tsrvs|tuavs)$")
retired = set(re.findall(r'"([0-9a-f]{16}\.(?:compute|pixel|vertex|mesh))"',
    (repo / "crates/jackdaniels-gpu/src/retired_shaders.rs").read_text(encoding="utf-8")))
selected = {}
for source in (repo / "shaders/replace").iterdir():
    if not source.is_file() or source.suffix not in {".hlsl", ".views", ".interface", ".cbvs", ".srvs", ".tsrvs", ".tuavs"} or source.stem.lower() in retired:
        continue
    name = source.with_suffix(".dxil").name if source.suffix == ".hlsl" else source.name
    if not pattern.fullmatch(name):
        raise RuntimeError("Unexpected shader name: " + name)
    selected[name] = repo / "target/shader-replace" / name
    if name == "191ecaed66eea3b1.compute.dxil":
        selected["nvidia-od/" + name] = repo / "target/shader-replace/nvidia-od" / name
digest = hashlib.sha256()
for name, source in sorted(selected.items()):
    digest.update(name.encode())
    digest.update(b"\0")
    digest.update(hashlib.sha256(source.read_bytes()).digest())
    dest = shaders / name
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, dest)
pinned = re.search(r'const SHADER_PACK_SHA256:\s*&str\s*=\s*"([^"]+)', 
    (repo / "launcher/src-tauri/src/pcsetup.rs").read_text(encoding="utf-8")).group(1)
if digest.hexdigest() != pinned:
    raise RuntimeError("Shader pack does not match the launcher")
if not any(shaders.glob("*.dxil")):
    raise RuntimeError("Missing compiled shaders")
licenses = payload / "licenses"
licenses.mkdir()
for src, name in [
    ("LICENSE", "LICENSE.txt"),
    ("crates/jackdaniels-overlay/assets/OFL.txt", "Archivo-OFL.txt"),
    ("crates/jackdaniels-gpu/d3d12ma/LICENSE.txt", "D3D12MA-LICENSE.txt"),
    ("crates/jackdaniels-gpu/d3d12ma/NOTICES.txt", "D3D12MA-NOTICES.txt"),
    ("crates/jackdaniels-gpu/src/nis/LICENSE.txt", "NIS-LICENSE.txt"),
    ("crates/jackdaniels-ultrawide/CREDITS.txt", "VI-Ultrawide-CREDITS.txt"),
]:
    shutil.copy2(repo / src, licenses / name)
with zipfile.ZipFile(work / "payload.zip", "w", zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
    for source in payload.rglob("*"):
        if source.is_file():
            archive.write(source, source.relative_to(payload).as_posix())
(work / "install.cmd").write_text(r"""@echo off
setlocal
set "DEST=%LOCALAPPDATA%\Programs\JACKDANIELS"
if exist "%DEST%\JACK'DANIELS.exe" (
  echo JACK'DANIELS is already installed. Replace bundled program files?
  choice /C YN /M "Continue"
  if errorlevel 2 exit /b 0
)
if not exist "%DEST%" mkdir "%DEST%"
if errorlevel 1 exit /b 1
tar.exe -xf "%~dp0payload.zip" -C "%DEST%"
if errorlevel 1 (
  echo Installation failed.
  pause
  exit /b 1
)
start "" "%DEST%\JACK'DANIELS.exe"
exit /b 0
""", encoding="ascii", newline="\r\n")
out = repo / "launcher" / "JACKDANIELS-2.0.1-Final-Setup.exe"
sed = f"""[Version]
Class=IEXPRESS
SEDVersion=3
[Options]
PackagePurpose=InstallApp
ShowInstallProgramWindow=1
HideExtractAnimation=0
UseLongFileName=1
InsideCompressed=0
CAB_FixedSize=0
CAB_ResvCodeSigning=0
RebootMode=N
InstallPrompt=
DisplayLicense=
FinishMessage=
TargetName={out}
FriendlyName=JACKDANIELS Setup
AppLaunched=cmd.exe /c install.cmd
PostInstallCmd=<None>
AdminQuietInstCmd=
UserQuietInstCmd=
SourceFiles=SourceFiles
[Strings]
FILE0="install.cmd"
FILE1="payload.zip"
[SourceFiles]
SourceFiles0={work}\\
[SourceFiles0]
%FILE0%=
%FILE1%=
"""
(work / "package.sed").write_text(sed, encoding="ascii")
subprocess.run([str(Path(os.environ["WINDIR"]) / "System32/iexpress.exe"), "/N", str(work / "package.sed")], check=True, creationflags=subprocess.CREATE_NO_WINDOW)
if not out.is_file() or out.stat().st_size < 1_000_000:
    raise RuntimeError("Installer was not produced")
print(out, out.stat().st_size, "bytes")
print("Build workspace:", work)
