// The user's own GitLab servers, from the recorded world. The original decrypts them from the global settings.
export const issueLinkServers = () => ({ gitlab: globalThis.recordedWorld?.gitlab ?? [] });
export const readyIssueLinkServers = async () => issueLinkServers();
