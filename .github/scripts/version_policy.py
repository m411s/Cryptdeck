"""Shared release policy. Update from project-standards via sync.py."""
import argparse
import json
import os
import re
import subprocess
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

NUMBER = r"(0|[1-9][0-9]*)"
VERSION = re.compile(r"\.".join([NUMBER] * 3) + rf"(?:-(alpha|beta|rc)\.{NUMBER})?")


def key(version, profile="all"):
    match = VERSION.fullmatch(version) if isinstance(version, str) else None
    if not match:
        raise ValueError(f"Invalid product version {version!r}")
    major, minor, patch, stage, serial = match.groups()
    if stage and (profile == "stable" or (profile == "quest" and stage != "rc")):
        raise ValueError(f"Unsupported prerelease {version!r}")
    return (int(major), int(minor), int(patch),
            ("alpha", "beta", "rc", None).index(stage), int(serial or 0))


def check(version, tags, profile="all"):
    candidate = key(version, profile)
    for tag in tags:
        if tag.startswith("v") and VERSION.fullmatch(tag[1:]) and candidate <= key(tag[1:]):
            raise ValueError(f"{version} must be newer than {tag}")


def suggestion(title, major):
    if re.fullmatch(r'Revert ".+"', title):
        return "review"  # the title GitHub proposes for a revert
    match = re.fullmatch(r"(feat|fix|perf|revert|docs|test|ci|build|refactor|chore|style|deps)(?:\([^)]+\))?(!)?: \S.*", title)
    if not match:
        raise ValueError("Use a Conventional Commit title, e.g. fix: handle empty input")
    kind, breaking = match.groups()
    if breaking:
        return "major" if major else "minor (breaking)"
    return {"feat": "minor", "fix": "patch", "perf": "patch", "revert": "review"}.get(kind, "none")


def manifest(source, ref=None):
    def read(path):
        if ref:
            return subprocess.check_output(["git", "show", f"{ref}:{path}"], text=True)
        return Path(path).read_text()

    if source == "cargo":
        import tomllib

        version = tomllib.loads(read("Cargo.toml"))["workspace"]["package"]["version"]
        packages = tomllib.loads(read("Cargo.lock"))["package"]
        for name in ("cryptdeck", "cryptdeck-core"):
            if [p["version"] for p in packages if p["name"] == name and "source" not in p] != [version]:
                raise ValueError(f"Update Cargo.lock for {name}")
        return version
    if source == "dotnet":
        project = ET.fromstring(read("src/Chlaemmerli/Chlaemmerli.csproj"))
        return project.findtext("./PropertyGroup/Version")
    if source == "npm":
        package = json.loads(read("package.json"))
        if "version" not in package and ref:
            return None
        version = package["version"]
        lock = json.loads(read("package-lock.json"))
        if (lock["version"], lock["packages"][""]["version"]) != (version, version):
            raise ValueError("Update package-lock.json with package.json")
        return version
    if source == "python":
        import ast

        tree = ast.parse(read("server.py"))
        values = [node.value for node in tree.body if isinstance(node, ast.Assign)
                  and any(isinstance(t, ast.Name) and t.id == "RELEASE" for t in node.targets)]
        if not values and ref:
            return None
        if len(values) == 1:
            return ast.literal_eval(values[0])
    raise ValueError("Missing product version")


def settings():
    top = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()
    return Path(top) / ".github/version.json"


def configuration():
    config = json.loads(settings().read_text())
    if config["profile"] not in ("quest", "stable", "all"):
        raise ValueError("Unknown release profile")
    return config["source"], config["profile"]


def validate_manifest(tags):
    source, profile = configuration()
    if source == "tags":
        return
    version = manifest(source)
    candidate = key(version, profile)
    base = os.getenv("BASE")
    previous, readable = None, True
    if base:
        if subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{base}^{{commit}}"],
                          stdout=subprocess.DEVNULL).returncode:
            raise ValueError("The comparison commit is unavailable")
        try:
            previous = manifest(source, base)
            if previous is not None:
                key(previous)
        except (ValueError, KeyError, TypeError, SyntaxError, subprocess.CalledProcessError) as error:
            # A PR must be able to repair a manifest that is already broken on main.
            print(f"Ignoring unreadable base manifest: {error}", file=sys.stderr)
            previous, readable = None, False
    if previous == version:
        return
    withdrawn = (previous is not None and "v" + previous not in tags
                 and candidate < key(previous))
    if previous is not None and not withdrawn:
        tags = tags + ["v" + previous]
    if not base or not readable or withdrawn:
        # A manual check, a repair or the withdrawal of an unpublished
        # version may return to the version that is already published.
        tags = [tag for tag in tags if tag != "v" + version]
    check(version, tags, profile)


def bump(version, part):
    major, minor, patch, stage, _ = key(version)
    if stage != 3 and part == "patch":
        return f"{major}.{minor}.{patch}"
    if part == "final":
        if stage == 3:
            raise ValueError("Only a prerelease can be finalized")
    elif part == "major":
        major, minor, patch = major + 1, 0, 0
    elif part == "minor":
        minor, patch = minor + 1, 0
    elif part == "patch":
        patch += 1
    else:
        raise ValueError("Unknown increment")
    return f"{major}.{minor}.{patch}"


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("version", nargs="?")
    parser.add_argument("--profile", choices=["all", "stable", "quest"],
                        help="Defaults to the profile in .github/version.json")
    parser.add_argument("--after", action="append", default=[], metavar="VERSION",
                        help="Another version the candidate must exceed, e.g. the one running in production")
    parser.add_argument("--manifest", action="store_true")
    parser.add_argument("--title")
    parser.add_argument("--bump", choices=["major", "minor", "patch", "final"])
    parser.add_argument("--tags", action="store_true", help="Compare with all local release tags")
    parser.add_argument("--current-tag", action="store_true", help="Triggered by the candidate tag")
    args = parser.parse_args()
    if args.tags or args.current_tag or args.bump or args.manifest:
        shallow = subprocess.check_output(["git", "rev-parse", "--is-shallow-repository"], text=True)
        if shallow.strip() != "false":
            raise ValueError("Release checks require full history and tags (fetch-depth: 0)")
    tags = subprocess.check_output(["git", "tag", "-l", "v*"], text=True).splitlines()
    # A rejected malformed push must not permanently block unrelated PRs.
    for tag in tags:
        if not VERSION.fullmatch(tag[1:]):
            print(f"Ignoring non-product tag {tag!r}", file=sys.stderr)
    if args.manifest:
        os.chdir(settings().parent.parent)
        validate_manifest(tags)
        return
    if args.title is not None:
        major = max((key(t[1:])[0] for t in tags if VERSION.fullmatch(t[1:])), default=0)
        print("Suggested bump:", suggestion(args.title, major))
    if args.version is not None:
        if args.profile is None:
            args.profile = configuration()[1] if settings().exists() else "all"
        key(args.version, args.profile)
        for other in args.after:
            key(other)
        extra = ["v" + v for v in args.after]
        if args.bump:
            candidate = bump(args.version, args.bump)
            check(candidate, tags + extra, args.profile)
            print(candidate)
            return
        if args.current_tag:
            tag = "v" + args.version
            if tag not in tags:
                raise ValueError(f"Missing release tag {tag}")
            target = subprocess.check_output(["git", "rev-parse", "--verify", f"refs/tags/{tag}^{{commit}}"], text=True)
            if target != subprocess.check_output(["git", "rev-parse", "HEAD"], text=True):
                raise ValueError("Release tag does not identify the checked-out commit")
            tags.remove(tag)
        check(args.version, (tags if args.tags or args.current_tag else []) + extra, args.profile)
    elif args.title is None:
        parser.error("Supply a version or PR title")


if __name__ == "__main__":
    try:
        main()
    except KeyError as error:
        sys.exit(f"Missing entry {error} in the manifest or .github/version.json")
    except (ValueError, TypeError, SyntaxError, OSError, ET.ParseError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
