"""Build disposable Xcode test projects around the app's own Swift sources and run
them on an iOS simulator.

The projects compile real files from apps/web/ios/App/App next to the XCTest files
in apps/web/ios/Tests. They never install over the OperaLibre app or touch its
sandbox. Without a simulator UDID, a simulator matching the selected Xcode SDK is
created for the run and deleted afterwards.
"""
from contextlib import contextmanager
from dataclasses import dataclass, field
import json
import os
import platform
from pathlib import Path
import re
import subprocess
import uuid

from simulator_runtime import select_ios_runtime

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / 'apps/web/ios/App/App'
TESTS = ROOT / 'apps/web/ios/Tests'
HOST_NAME = 'TestHost'
HOST_BUNDLE_ID = 'com.operalibre.tests.host'

# UIKit image rendering and window geometry need an initialized application with a
# window scene. iOS 27 also stops apps that never adopt the scene lifecycle.
HOST_SOURCE = '''import UIKit

@main
final class TestHost: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication,
                     configurationForConnecting session: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = TestHostScene.self
        return configuration
    }
}

final class TestHostScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession,
               options connectionOptions: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        self.window = window
    }
}
'''


@dataclass
class TestBundle:
    """One XCTest bundle: its target name, the Swift files it compiles, and what it needs."""
    name: str
    sources: list
    capacitor: bool = False
    hosted: bool = False
    # Files written next to the project, for stand-ins of app types the bundle
    # must not pull in (name -> Swift source).
    stubs: dict = field(default_factory=dict)


def app_sources(*names):
    return [APP / name for name in names]


def test_sources(*names):
    return [TESTS / name for name in names]


def capacitor_version():
    """The capacitor-swift-pm version the app itself builds against."""
    manifest = (ROOT / 'apps/web/ios/App/CapApp-SPM/Package.swift').read_text()
    match = re.search(r'capacitor-swift-pm\.git",\s*exact:\s*"([^"]+)"', manifest)
    if not match:
        raise SystemExit('capacitor-swift-pm version not found in CapApp-SPM/Package.swift')
    return match.group(1)


def _quote(value):
    return json.dumps(str(value))


def generate_project(out, name, bundles, configuration='Debug'):
    """Write out/<name>.xcodeproj with one scheme, <name>, that tests every bundle."""
    out.mkdir(parents=True, exist_ok=True)
    project = out / f'{name}.xcodeproj'
    project.mkdir(exist_ok=True)
    objects = {}
    opt_level = '-O' if configuration == 'Release' else '-Onone'

    def add(kind, fields):
        identifier = f'{len(objects) + 1:024X}'
        objects[identifier] = f'isa = {kind}; {fields}'
        return identifier

    def phase(kind, build_files):
        return add(kind, f'buildActionMask = 2147483647; files = ({",".join(build_files)}); '
                         'runOnlyForDeploymentPostprocessing = 0;')

    def file_refs(paths):
        refs = [add('PBXFileReference', f'lastKnownFileType = sourcecode.swift; path = {_quote(p)}; '
                                        'sourceTree = "<absolute>";') for p in paths]
        return refs, [add('PBXBuildFile', f'fileRef = {ref};') for ref in refs]

    def configuration_list(settings):
        config = add('XCBuildConfiguration', f'name = {configuration}; buildSettings = {{{settings}}};')
        return add('XCConfigurationList', f'buildConfigurations = ({config}); '
                                          f'defaultConfigurationIsVisible = 0; defaultConfigurationName = {configuration};')

    def settings(bundle_id, extra=''):
        return f'''CLANG_ENABLE_MODULES = YES; GENERATE_INFOPLIST_FILE = YES; SWIFT_VERSION = 5.0;
IPHONEOS_DEPLOYMENT_TARGET = 15.0; SDKROOT = iphoneos; SUPPORTED_PLATFORMS = "iphoneos iphonesimulator";
TARGETED_DEVICE_FAMILY = "1,2"; PRODUCT_BUNDLE_IDENTIFIER = {bundle_id};
PRODUCT_NAME = "$(TARGET_NAME)"; CODE_SIGNING_ALLOWED = NO;
LD_RUNPATH_SEARCH_PATHS = "$(inherited) @executable_path/Frameworks @loader_path/Frameworks";
SWIFT_OPTIMIZATION_LEVEL = "{opt_level}";{extra}'''

    group_children = []
    targets = []
    target_attributes = []
    package_refs = []
    package = None
    host_target = None

    if any(bundle.hosted for bundle in bundles):
        host_file = out / f'{HOST_NAME}.swift'
        host_file.write_text(HOST_SOURCE)
        refs, builds = file_refs([host_file])
        product = add('PBXFileReference', f'explicitFileType = wrapper.application; path = {HOST_NAME}.app; '
                                          'sourceTree = BUILT_PRODUCTS_DIR;')
        group_children += refs + [product]
        host_settings = settings(HOST_BUNDLE_ID, '\nINFOPLIST_KEY_UIApplicationSceneManifest_Generation = YES;')
        host_target = add('PBXNativeTarget', f'buildConfigurationList = {configuration_list(host_settings)}; '
                          f'buildPhases = ({phase("PBXSourcesBuildPhase", builds)},{phase("PBXFrameworksBuildPhase", [])}); '
                          f'buildRules = (); dependencies = (); name = {HOST_NAME}; productName = {HOST_NAME}; '
                          f'productReference = {product}; productType = "com.apple.product-type.application"; '
                          'packageProductDependencies = ();')
        targets.append((host_target, f'{HOST_NAME}.app', HOST_NAME, False))

    for bundle in bundles:
        stub_paths = []
        for file_name, contents in bundle.stubs.items():
            path = out / bundle.name / file_name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(contents)
            stub_paths.append(path)
        refs, builds = file_refs([*bundle.sources, *stub_paths])
        product_builds = []
        product_dependencies = []
        if bundle.capacitor:
            if package is None:
                package = add('XCRemoteSwiftPackageReference',
                              'repositoryURL = "https://github.com/ionic-team/capacitor-swift-pm.git"; '
                              f'requirement = {{kind = exactVersion; version = {_quote(capacitor_version())};}};')
                package_refs.append(package)
            for product_name in ('Capacitor', 'Cordova'):
                dependency = add('XCSwiftPackageProductDependency', f'package = {package}; productName = {product_name};')
                product_dependencies.append(dependency)
                product_builds.append(add('PBXBuildFile', f'productRef = {dependency};'))
        product = add('PBXFileReference', f'explicitFileType = wrapper.cfbundle; path = {bundle.name}.xctest; '
                                          'sourceTree = BUILT_PRODUCTS_DIR;')
        group_children += refs + [product]
        extra = ''
        dependencies = ''
        if bundle.hosted:
            extra = f'\nTEST_HOST = "$(BUILT_PRODUCTS_DIR)/{HOST_NAME}.app/{HOST_NAME}"; BUNDLE_LOADER = "$(TEST_HOST)";'
            dependencies = add('PBXTargetDependency', f'target = {host_target};')
        bundle_id = 'com.operalibre.tests.' + re.sub(r'[^a-z0-9]+', '-', bundle.name.lower())
        target = add('PBXNativeTarget', f'buildConfigurationList = {configuration_list(settings(bundle_id, extra))}; '
                     f'buildPhases = ({phase("PBXSourcesBuildPhase", builds)},{phase("PBXFrameworksBuildPhase", product_builds)}); '
                     f'buildRules = (); dependencies = ({dependencies}); name = {bundle.name}; productName = {bundle.name}; '
                     f'productReference = {product}; productType = "com.apple.product-type.bundle.unit-test"; '
                     f'packageProductDependencies = ({",".join(product_dependencies)});')
        if bundle.hosted:
            target_attributes.append(f'{target} = {{TestTargetID = {host_target};}};')
        targets.append((target, f'{bundle.name}.xctest', bundle.name, True))

    group = add('PBXGroup', f'children = ({",".join(group_children)}); sourceTree = "<group>";')
    project_configs = configuration_list(settings('com.operalibre.tests'))
    root = add('PBXProject', f'attributes = {{LastUpgradeCheck = 2600; TargetAttributes = {{{"".join(target_attributes)}}};}}; '
               f'buildConfigurationList = {project_configs}; compatibilityVersion = "Xcode 14.0"; '
               f'developmentRegion = en; knownRegions = (en,Base); mainGroup = {group}; projectDirPath = ""; '
               f'projectRoot = ""; targets = ({",".join(t[0] for t in targets)}); '
               f'packageReferences = ({",".join(package_refs)});')
    (project / 'project.pbxproj').write_text(
        '// !$*UTF8*$!\n{ archiveVersion = 1; classes = {}; objectVersion = 56; objects = {\n'
        + '\n'.join(f'{key} = {{{value}}};' for key, value in objects.items())
        + f'\n}}; rootObject = {root}; }}\n')

    def reference(target, product, target_name):
        return (f'<BuildableReference BuildableIdentifier="primary" BlueprintIdentifier="{target}" '
                f'BuildableName="{product}" BlueprintName="{target_name}" '
                f'ReferencedContainer="container:{name}.xcodeproj"/>')

    entries = ''.join(
        f'<BuildActionEntry buildForTesting="YES" buildForRunning="{"NO" if is_test else "YES"}" '
        f'buildForProfiling="NO" buildForArchiving="NO" buildForAnalyzing="YES">{reference(*t[:3])}</BuildActionEntry>'
        for t in targets for is_test in [t[3]])
    testables = ''.join(f'<TestableReference skipped="NO">{reference(*t[:3])}</TestableReference>'
                        for t in targets if t[3])
    macro = f'<MacroExpansion>{reference(host_target, f"{HOST_NAME}.app", HOST_NAME)}</MacroExpansion>' if host_target else ''
    schemes = project / 'xcshareddata/xcschemes'
    schemes.mkdir(parents=True, exist_ok=True)
    (schemes / f'{name}.xcscheme').write_text(
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        f'<Scheme LastUpgradeVersion="2600" version="1.3"><BuildAction><BuildActionEntries>{entries}'
        f'</BuildActionEntries></BuildAction><TestAction buildConfiguration="{configuration}" shouldUseLaunchSchemeArgsEnv="YES">'
        f'{macro}<Testables>{testables}</Testables></TestAction></Scheme>')
    return project


@contextmanager
def simulator(udid=None, device_type=None, label='OperaLibreTests'):
    """Yield a booted simulator UDID. One that is passed in is left as it was found,
    apart from the test host app; one created here is deleted afterwards."""
    if udid:
        try:
            yield udid
        finally:
            subprocess.run(['xcrun', 'simctl', 'uninstall', udid, HOST_BUNDLE_ID], check=False,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return
    sdk_version = subprocess.check_output(
        ['xcrun', '--sdk', 'iphonesimulator', '--show-sdk-version'], text=True).strip()
    runtimes = json.loads(subprocess.check_output(['xcrun', 'simctl', 'list', 'runtimes', '-j']))['runtimes']
    try:
        runtime = select_ios_runtime(runtimes, sdk_version)
    except ValueError as error:
        raise SystemExit(f'{error} Or pass the UDID of a booted simulator.') from error
    device_type = device_type or next(
        d['identifier'] for d in runtime['supportedDeviceTypes'] if d['name'].startswith('iPhone'))
    print(f'Using iOS Simulator {runtime["version"]} ({device_type}) with SDK {sdk_version}', flush=True)
    created = subprocess.check_output(
        ['xcrun', 'simctl', 'create', f'{label}-{uuid.uuid4().hex[:8]}', device_type, runtime['identifier']],
        text=True).strip()
    try:
        subprocess.run(['xcrun', 'simctl', 'boot', created], check=True)
        subprocess.run(['xcrun', 'simctl', 'bootstatus', created, '-b'], check=True)
        yield created
    finally:
        subprocess.run(['xcrun', 'simctl', 'shutdown', created], check=False)
        subprocess.run(['xcrun', 'simctl', 'delete', created], check=False)


@contextmanager
def background_build(project, scheme, out, configuration='Debug'):
    """Build the scheme's tests while the caller boots a simulator.

    Yields a function that waits for the build and raises if it failed. Follow it
    with run_tests(..., prebuilt=True) and the same `out` and configuration."""
    command = [
        'xcodebuild', '-project', str(project), '-scheme', scheme, '-configuration', configuration,
        # No simulator exists yet, so name this machine's architecture rather
        # than build every one the simulator SDK supports.
        '-destination', 'generic/platform=iOS Simulator', f'ARCHS={platform.machine()}',
        '-derivedDataPath', str(out / 'DerivedData'),
    ]
    spm_cache = os.environ.get('IOS_SIMULATOR_SPM_CACHE')
    if spm_cache:
        command += ['-clonedSourcePackagesDirPath', str(spm_cache)]
    command.append('build-for-testing')
    process = subprocess.Popen(command)

    def finish():
        if process.wait():
            raise subprocess.CalledProcessError(process.returncode, command)

    try:
        yield finish
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait()


def run_tests(project, scheme, udid, out, time_allowance, result_bundle=None,
              quiet=False, configuration='Debug', cloned_packages_dir=None, prebuilt=False):
    """Run the scheme's tests serially on the simulator; raises on any failure."""
    command = [
        'xcodebuild', '-project', str(project), '-scheme', scheme, '-configuration', configuration,
        '-destination', f'platform=iOS Simulator,id={udid}', '-derivedDataPath', str(out / 'DerivedData'),
        '-parallel-testing-enabled', 'NO', '-test-timeouts-enabled', 'YES',
        '-maximum-test-execution-time-allowance', str(time_allowance),
    ]
    spm_cache = cloned_packages_dir or os.environ.get('IOS_SIMULATOR_SPM_CACHE')
    if spm_cache:
        command += ['-clonedSourcePackagesDirPath', str(spm_cache)]
    if result_bundle:
        command += ['-resultBundlePath', str(result_bundle)]
    if quiet:
        command.append('-quiet')
    subprocess.run(command + ['test-without-building' if prebuilt else 'test'], check=True)


def simulator_argument(argv, usage):
    """The optional booted-simulator UDID a runner script was given."""
    if len(argv) > 2:
        raise SystemExit(usage)
    return argv[1] if len(argv) == 2 else None
