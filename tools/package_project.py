"""Create a slim, runnable Windows delivery. Original files are never removed."""
from pathlib import Path
import argparse, hashlib, json, shutil, sys, zipfile
if hasattr(sys.stdout, 'reconfigure'): sys.stdout.reconfigure(encoding='utf-8')
root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--name', default='czxt3.0-精简版')
parser.add_argument('--output-dir', type=Path, default=root.parent)
parser.add_argument('--include-env', action='store_true', help='Include the local .env, including its API key; share privately.')
args = parser.parse_args()
if Path(args.name).name != args.name or args.name in ('.', '..'):
    raise SystemExit('name must be one directory name')
output_dir = args.output_dir.resolve()
out = output_dir / args.name
archive = output_dir / (args.name + '.zip')
if out.exists() or archive.exists():
    raise SystemExit('Destination already exists; choose a different --name to preserve existing files.')
files = []
for folder in ['backend/src', 'backend/include', 'prompts', 'examples']:
    files.extend(p for p in (root/folder).rglob('*') if p.is_file() and '__pycache__' not in p.parts)
for filename in ['Cargo.toml','Cargo.lock','backend/Cargo.toml','README.md','.env.example','.gitignore','.cargo/config.toml','启动.cmd','启动.ps1']:
    files.append(root/filename)
for filename in ['index.html','app.js','core.js','style.css','design.css','favicon.svg']:
    files.append(root/'frontend'/filename)
for filename in ['frontend_regression.cjs','verify_archive.cjs','verify_hybrid.py','package_project.py','project-build-runner.cmd','project-build-runner.ps1']:
    files.append(root/'tools'/filename)
if args.include_env:
    files.append(root/'.env')
for p in files:
    if not p.is_file(): raise SystemExit(f'Missing delivery file: {p.relative_to(root)}')
if args.include_env:
    key = next((line.partition('=')[2].strip() for line in (root/'.env').read_text(encoding='utf-8-sig').splitlines() if line.startswith('DEEPSEEK_API_KEY=')), '')
    if not key or key == 'your_key_here':
        raise SystemExit('Local .env has no configured DEEPSEEK_API_KEY; packaging refused')
for line in (root/'.env.example').read_text(encoding='utf-8-sig').splitlines():
    if line.startswith('DEEPSEEK_API_KEY=') and line.partition('=')[2].strip() not in ('', 'your_key_here'):
        raise SystemExit('.env.example contains a non-placeholder key; packaging refused')
binary = next((p for p in [root/'target/debug/os-kernel-review-agent.exe', root/'bin/os-kernel-review-agent-updated.exe', root/'bin/os-kernel-review-agent.exe'] if p.is_file()), None)
if binary is None: raise SystemExit('Build the Windows executable first: cargo build --locked')
output_dir.mkdir(parents=True, exist_ok=True)
out.mkdir()
manifest = []
for p in files:
    relative = p.relative_to(root)
    destination = out/relative
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(p, destination)
    manifest.append({'file':relative.as_posix(),'bytes':p.stat().st_size,'sha256':hashlib.sha256(p.read_bytes()).hexdigest()})
(out/'bin').mkdir()
shutil.copy2(binary,out/'bin/os-kernel-review-agent.exe')
manifest.append({'file':'bin/os-kernel-review-agent.exe','bytes':binary.stat().st_size,'sha256':hashlib.sha256(binary.read_bytes()).hexdigest()})
(out/'DELIVERY_MANIFEST.json').write_text(json.dumps(manifest,ensure_ascii=False,indent=2),encoding='utf8')
with zipfile.ZipFile(archive,'w',zipfile.ZIP_DEFLATED,compresslevel=6) as z:
    for p in out.rglob('*'):
        if p.is_file(): z.write(p,Path(args.name)/p.relative_to(out))
with zipfile.ZipFile(archive) as z:
    assert z.testzip() is None
    assert not any((Path(n).name=='.env' and not args.include_env) or any(part in ('target','.cache','uploads','reports','.git','.agents','prototype') for part in Path(n).parts) for n in z.namelist())
print(json.dumps({'folder':str(out),'archive':str(archive),'files':len(manifest)+1,'unpacked_MiB':round(sum(p.stat().st_size for p in out.rglob('*') if p.is_file())/1048576,2),'zip_MiB':round(archive.stat().st_size/1048576,2),'frontend_files':6,'includes_env':args.include_env,'original_files_deleted':0},ensure_ascii=False,indent=2))
