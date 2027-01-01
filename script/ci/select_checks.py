"""Select affected checks conservatively. Unfamiliar paths run everything."""
import json
import os
from pathlib import Path
import re
import subprocess
import tomllib

CHECKS = {'server', 'server_windows', 'launcher', 'web', 'web_lifecycle', 'playback', 'android',
          'apple', 'mac_host', 'carplay', 'bookplayer', 'formal'}
FORMAL_INPUTS = {
    'apps/server/src/progress.rs', 'apps/server/src/storage.rs',
    'apps/web/src/reliability.ts', 'apps/web/src/useLibrary.ts',
    'apps/web/src/usePlaybackRestore.ts', 'apps/web/src/useProgressSync.ts',
    'apps/web/src/usePlaybackControls.ts',
}
# Gift contract tests in the server job read these through the gift modules.
GIFT_CONTRACT_INPUTS = {
    'apps/web/src/mediaFiles.ts', 'apps/web/src/readalong.ts',
    'apps/web/src/syncGeneration.ts',
}
# Server code the BookPlayer contract test reaches: sign-in, the /abs and OPDS
# routes, their streamed listings, progress, downloads and the test's fixtures.
# Pull requests run that Mac job only for these. Pushes to main run it for any
# server change, so an indirect break is still caught.
BOOKPLAYER_INPUTS = {
    'apps/server/src/abs.rs', 'apps/server/src/app.rs', 'apps/server/src/auth.rs',
    'apps/server/src/book_zip.rs', 'apps/server/src/catalogue.rs',
    'apps/server/src/error.rs', 'apps/server/src/library/mod.rs',
    'apps/server/src/media.rs', 'apps/server/src/opds.rs',
    'apps/server/src/progress.rs',
    'apps/server/src/http_tests/backup_and_accounts.rs',
    'apps/server/src/http_tests/mod.rs', 'apps/server/src/http_tests/third_party.rs',
}
# No job in ci.yml reads these, and the selection job already lints them. They
# still select one check: an empty selection means metadata only, which skips
# the security audits and CodeQL.
STANDALONE_WORKFLOWS = {
    f'.github/workflows/{name}.yml' for name in (
        'docs', 'nightly', 'performance', 'retry-lost-runners',
        'security', 'website',
    )
}
VERSION_FILES = {
    f'apps/{component}/Cargo.{extension}': f'operalibre-{component}'
    for component in ('server', 'launcher') for extension in ('toml', 'lock')
}


# The Blood versions of these have workflows of their own, and nothing here builds them.
BLOOD = re.compile(r'(apps/[a-z]+|addons/readalong-sync|share-broker|script)-blood/')


def gift_contract_input(path):
    """Web and Android gift code is checked against real server output."""
    if path in GIFT_CONTRACT_INPUTS:
        return True
    return (path.startswith(('apps/web/src/', 'apps/web/test/', 'apps/web/android/'))
            and path.rsplit('/', 1)[-1].lower().startswith('gift'))


def select(paths, pull_request=False):
    """Pull requests narrow the BookPlayer job; every other caller keeps it broad."""
    selected = set()
    for path in paths:
        if path.startswith('docs/') or path in {'README.md', 'CHANGELOG.md', 'AGENTS.md', 'CONTRIBUTING.md', 'LICENSE.md', 'REVIEW.md'}:
            continue
        if path in FORMAL_INPUTS:
            selected.add('formal')
        if gift_contract_input(path):
            # Only the server job generates the fixtures these contracts need.
            selected.add('server')
        if path.startswith('verification/'):
            selected.add('formal')
        elif path.startswith('apps/server/'):
            selected.update({'server', 'server_windows', 'playback', 'web'})
            if not pull_request or path in BOOKPLAYER_INPUTS:
                selected.add('bookplayer')
        elif path.startswith('apps/launcher/'):
            selected.update({'launcher', 'server_windows', 'web'})
        elif path.startswith('apps/web/ios/'):
            selected.update({'apple', 'carplay', 'web'})
        elif path.startswith('apps/web/android/'):
            selected.update({'android', 'web'})
        elif path.startswith('apps/web/'):
            # The browser shards use Vite fixtures. Real server behavior is
            # covered separately by playback, and native shells don't run here.
            selected.update({'web', 'web_lifecycle', 'playback', 'android'})
        elif path.startswith('apps/macos/') or path in {'Package.swift', 'Package.resolved'}:
            selected.update({'apple', 'mac_host'})
        elif path.startswith(('com-operalibre-site/', 'addons/readalong-sync/')) or BLOOD.match(path):
            continue
        elif path.startswith('share-broker/'):
            selected.update({'web', 'server'})
        elif path in STANDALONE_WORKFLOWS:
            selected.add('web')
        else:
            # Scripts, manifests, release assets and new areas can affect multiple
            # consumers. Opt out only after their dependencies are understood.
            return CHECKS.copy()
    return selected


def only_package_version(path, before, after):
    """Ignore our own stable version, never dependency versions or other fields."""
    if path not in VERSION_FILES:
        return False
    documents = []
    for content in (before, after):
        try:
            document = tomllib.loads(content)
            packages = document['package']
            if path.endswith('.toml'):
                packages = [packages]
            own = [package for package in packages if package['name'] == VERSION_FILES[path]]
            if len(own) != 1 or not re.fullmatch(r'(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}', own[0]['version']):
                return False
            del own[0]['version']
            documents.append(json.dumps(document, sort_keys=True))
        except (ValueError, KeyError, TypeError):
            return False
    return documents[0] == documents[1]


def select_revision(base, head, pull_request=False):
    """Return the selected checks and whether the diff contains only server Rust sources."""
    # Match the PR's three-dot diff, including when its base has moved ahead.
    ancestor = subprocess.check_output(['git', 'merge-base', base, head]).decode().strip()
    paths = subprocess.check_output([
        'git', 'diff', '--name-only', '--no-renames', '-z', ancestor, head,
    ]).decode().split('\0')
    paths = list(filter(None, paths))
    # Check the full diff before dropping version-only manifest changes.
    server_rust_only = bool(paths) and all(
        path.startswith('apps/server/src/') and path.endswith('.rs') for path in paths
    )
    relevant = []
    for path in paths:
        if path in VERSION_FILES:
            try:
                before, after = [subprocess.check_output(
                    ['git', 'show', f'{revision}:{path}'], stderr=subprocess.DEVNULL,
                ).decode() for revision in (ancestor, head)]
            except subprocess.CalledProcessError:
                pass  # Added or deleted manifests still need their normal checks.
            else:
                if only_package_version(path, before, after):
                    continue
        relevant.append(path)
    return select(relevant, pull_request), server_rust_only


def select_push(base, head):
    # New branches, missing history and rewritten refs need a full run.
    # For a fast-forward the merge base is exactly the pre-push tip,
    # including every commit when several land together.
    if not base or set(base) == {'0'}:
        return CHECKS
    if subprocess.run(['git', 'merge-base', '--is-ancestor', base, head]).returncode:
        return CHECKS
    selected, _ = select_revision(base, head)
    return selected


if __name__ == '__main__':
    server_rust_only_pr = False
    if os.environ.get('GITHUB_EVENT_NAME') == 'pull_request':
        selected, server_rust_only_pr = select_revision(
            os.environ['BASE_SHA'], os.environ['HEAD_SHA'], pull_request=True)
    elif os.environ.get('GITHUB_EVENT_NAME') == 'push':
        selected = select_push(os.environ.get('PUSH_BASE'), os.environ['GITHUB_SHA'])
    else:
        selected = CHECKS
    with Path(os.environ['GITHUB_OUTPUT']).open('a') as output:
        for check in sorted(CHECKS):
            output.write(f'{check}={str(check in selected).lower()}\n')
        output.write(f'metadata_only={str(not selected).lower()}\n')
        output.write(f'server_rust_only_pr={str(server_rust_only_pr).lower()}\n')
