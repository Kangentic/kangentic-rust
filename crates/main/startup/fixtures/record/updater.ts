// The updater: what its errors mean. What it does over a run of the app has changed since, and is in ../newer/.
import {
  hasTransientNetworkCause, isAuthorizationCanceledError, isAuthorizationRefusedError, isElevationDeniedError,
  isNoSpaceError, isPackageManagerMissingError, isPrereleaseWithNoMatchingRelease, isReadOnlyVolumeError, isResourceUnavailableError, isSignatureRequirementError,
  isSudoFallbackFailure, isTransientUpdaterError, pacmanFilesListDirectory, signatureRequirementReport, updaterLogger, withoutUrlQueries,
} from '../../../../../src/main/updater';

interface Failure { name: string; message: string; code?: string | number; stack: string }

const failure = (message: string, code?: string | number, name = 'Error'): Failure => (
  { name, message, ...(code === undefined ? {} : { code }), stack: `${name}: ${message}\n    at recorded (app.js:1:1)` }
);
const thrown = ({ name, message, code, stack }: Failure): Error => {
  const error = Object.assign(new Error(message), code === undefined ? {} : { code });
  error.name = name;
  error.stack = stack;
  return error;
};
const described = (error: Error & { code?: unknown }): unknown[] => [error.name, error.message, error.code ?? null, error.stack?.includes('at recorded') ? error.stack : null];

function errorMeaning(spec: Failure, version: string): unknown {
  const error = thrown(spec);
  const without = withoutUrlQueries(error);
  const report = signatureRequirementReport(error);
  return {
    transient: isTransientUpdaterError(error),
    transientCause: hasTransientNetworkCause(error),
    elevationDenied: isElevationDeniedError(error),
    authorizationRefused: isAuthorizationRefusedError(error),
    authorizationCanceled: isAuthorizationCanceledError(error),
    readOnlyVolume: isReadOnlyVolumeError(error),
    noSpace: isNoSpaceError(error),
    signatureRequirement: isSignatureRequirementError(error),
    packageManagerMissing: isPackageManagerMissingError(error),
    sudoFallback: isSudoFallbackFailure(error),
    resourceUnavailable: isResourceUnavailableError(error),
    prerelease: isPrereleaseWithNoMatchingRelease(error, version),
    withoutQueries: described(without),
    sameError: without === error,
    signatureReport: [described(report.error), report.fingerprint],
  };
}

function logLine(message: string): string {
  const real = console.log;
  let line = '';
  console.log = (text: string) => { line = text; };
  try {
    updaterLogger.info(message);
  } finally {
    console.log = real;
  }
  return line;
}

const URL_WITH_QUERY = 'https://assets.example.test/1/app.zip?sp=r&sig=fake%2Bvalue&jwt=a.b.c';
const FEED = 'Cannot parse releases feed: Error: Unable to find latest version on GitHub (https://example.com/releases/latest), please ensure a production release exists: HttpError: 504 \n"method: GET';
const SIGNATURE = 'Code signature at URL file:///Users/dev/Library/Caches/app.ShipIt/update.1VC5jWG/App.app/ did not pass validation: code failed to satisfy specified code requirement(s)';
const READ_ONLY = 'Cannot update while running on a read-only volume. The application is on a read-only volume.';
const NO_SPACE = 'ditto: /Users/dev/Library/Caches/app.ShipIt/update.4kPqZ2/App.app/Info.plist: No space left on device\nditto: Couldn\u2019t read pkzip signature.';
const NO_PACKAGE_MANAGER = 'Neither dpkg nor apt command found. Cannot install .deb package.';
const SUDO = 'Command sudo exited with code 1';
const EAGAIN = 'The operation couldn\u2019t be completed. Resource temporarily unavailable';
const authorization = (status: number | string): string => `The operation couldn\u2019t be completed. (OSStatus error ${status}.)`;
const download = (status: number, url = URL_WITH_QUERY): string => `Cannot download "${url}", status ${status}: Status text`;

const ERRORS: Failure[] = [
  ...['ECONNRESET', 'ETIMEDOUT', 'EAI_AGAIN', 'ENOTFOUND', 'ENETUNREACH', 'EPIPE', 'ECONNREFUSED', 'ENOENT', 'ENOSPC', 'EACCES', '', 'ERR_UPDATER_NO_PUBLISHED_VERSIONS', 'ERR_UPDATER_INVALID_SIGNATURE',
    'HTTP_ERROR_500', 'HTTP_ERROR_599', 'HTTP_ERROR_408', 'HTTP_ERROR_429', 'HTTP_ERROR_618', 'HTTP_ERROR_404', 'HTTP_ERROR_5000', 'HTTP_ERROR_500\n'].map((code) => failure('it failed', code)),
  ...['net::ERR_NETWORK_CHANGED', 'xnet::ERR_', 'NET::ERR_X', 'request has been ABORTED by the server while pipe', 'Cannot pipe "/a/update.zip": ENOENT', 'cannot PIPE "a\nb":', 'Cannot pipe "a',
    download(618), download(503), download(429), download(403), download(404, 'https://assets.example.test/status 503:/app.zip'), 'Unexpected status 503: Busy', `CANNOT download "x", status 503: Busy`,
    FEED, FEED.replace('504', '404'), FEED.replace('504', '5042'), FEED.replace('HttpError: 504', 'Error: connect ECONNREFUSED 127.0.0.1:443'), 'HttpError: 504', NO_SPACE, SIGNATURE,
    SIGNATURE.replace('update.1VC5jWG', 'myupdate.x/update.y/update.z'), READ_ONLY, NO_PACKAGE_MANAGER, SUDO, 'Command sudo exited with code 12', 'Install failed: Command sudo exited with code 1 (stderr)',
    'Command pkexec exited with code 126', 'Command beesu exited with code 127', 'Command sudo exited with code 126', 'Command pkexec exited with code 1', 'Command pkexec exited with code 1267',
    'Command pkexecutor exited with code 126', 'Command dpkg exited with code 1', EAGAIN, authorization(-60005), authorization(-60006), authorization(-600051), 'OSStatus error -60006', 'xOSStatus error -60005',
    'No published versions on GitHub', '', 'EROFS: read-only file system'].map((message) => failure(message)),
  failure('No feed', 'ERR_UPDATER_INVALID_RELEASE_FEED'), failure('HttpError: 500', 'ERR_UPDATER_INVALID_RELEASE_FEED'), failure('ENOTFOUND', 'ERR_UPDATER_LATEST_VERSION_NOT_FOUND'), failure('HttpError: 500', 'ERR_UPDATER_NO_CHECKSUM'),
  failure(authorization(-60005), -60005), failure(`Cannot fetch ${URL_WITH_QUERY}`, 'ERR_SOMETHING', 'HttpError'), { ...failure('Update failed'), stack: `Error: Update failed\n    at recorded (${URL_WITH_QUERY}:1:1)` },
];

export default {
  'updater-errors': { call: errorMeaning, inputs: [...ERRORS.map((spec): [Failure, string] => [spec, '0.41.0-dev.1']), ...['0.41.0', '1.2-dev', 'v0.41.0-dev', '10.20.30-'].map((version): [Failure, string] => [failure('No published versions on GitHub'), version])] },
  'updater-log-line': {
    call: logLine,
    inputs: [download(403), 'from http://a.example.test/x#token to HTTPS://b.example.test/y?q=1 done', "open 'https://a.example.test/x?sig=fake' failed", 'Is this a question? Yes', 'https://a.example.test/x', 'xhttps://a.example.test/x?y', 'https://?q', 'https://a.example.test?', ''].map((text) => [text]),
  },
  'pacman-files': {
    call: pacmanFilesListDirectory,
    inputs: [['opt/App/resources/', '/opt/App/resources'], ['%FILES%\nopt/\nopt/App/resources/app.asar', '/opt/App/resources'], [' opt/App/resources/ \r\n', '//opt/App/resources//'], ['/', '/'], ['opt/App/resources', '/opt/App/resources'], ['', '']],
  },
};
