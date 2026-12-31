function suppressConditionalMediation() {
  const scope = globalThis;
  const replaceMethod = (owner, name, replacement) => {
    const existing = Object.getOwnPropertyDescriptor(owner, name);
    Object.defineProperty(owner, name, {
      value: replacement,
      writable: existing ? existing.writable !== false : true,
      configurable: existing ? existing.configurable !== false : true,
      enumerable: existing ? existing.enumerable === true : false
    });
  };
  const publicKeyCredential = scope.PublicKeyCredential;
  if (publicKeyCredential) {
    if (typeof publicKeyCredential.isConditionalMediationAvailable === "function") {
      replaceMethod(publicKeyCredential, "isConditionalMediationAvailable", function isConditionalMediationAvailable() {
        return Promise.resolve(false);
      });
    }
    const originalCapabilities = publicKeyCredential.getClientCapabilities;
    if (typeof originalCapabilities === "function") {
      replaceMethod(publicKeyCredential, "getClientCapabilities", function getClientCapabilities() {
        return Promise.resolve(originalCapabilities.call(this)).then((capabilities) => {
          const reported = { ...capabilities ?? {} };
          reported.conditionalGet = false;
          reported.conditionalCreate = false;
          return reported;
        });
      });
    }
  }
  const containerPrototype = scope.CredentialsContainer?.prototype;
  if (!containerPrototype) return;
  const withheldRequest = (signal) => new Promise((_resolve, reject) => {
    if (!signal) return;
    const abortReason = () => signal.reason ?? new scope.DOMException("The operation was aborted.", "AbortError");
    if (signal.aborted) {
      reject(abortReason());
      return;
    }
    signal.addEventListener("abort", () => reject(abortReason()), { once: true });
  });
  for (const methodName of ["get", "create"]) {
    const original = containerPrototype[methodName];
    if (typeof original !== "function") continue;
    replaceMethod(containerPrototype, methodName, {
      // An object literal's method keeps the original's name (`get`, `create`).
      [methodName](...callArguments) {
        const options2 = callArguments[0];
        if (options2 && options2.mediation === "conditional") return withheldRequest(options2.signal);
        return original.apply(this, callArguments);
      }
    }[methodName]);
  }
}
