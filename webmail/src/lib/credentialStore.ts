/**
 * Ask the browser password manager to save the credential after a
 * successful sign-in. SPA logins (preventDefault + no navigation) often
 * never trigger Chrome's "Save password?" prompt on their own, so we call
 * the Credential Management API explicitly. Feature-detected and silent on
 * failure: unsupported browsers keep the normal form-autocomplete path.
 */
interface PasswordCredentialInit {
  id: string;
  password: string;
  name?: string;
}

type PasswordCredentialCtor = new (init: PasswordCredentialInit) => Credential;

export async function storePasswordCredential(
  id: string,
  password: string,
  name?: string,
): Promise<boolean> {
  try {
    if (!id || !password) return false;
    if (typeof window === 'undefined' || !window.isSecureContext) return false;
    const ctor = (window as unknown as { PasswordCredential?: PasswordCredentialCtor })
      .PasswordCredential;
    if (!ctor || !navigator.credentials?.store) return false;
    const credential = new ctor({ id, password, name: name || id });
    await navigator.credentials.store(credential);
    return true;
  } catch {
    return false;
  }
}
