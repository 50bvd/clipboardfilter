# Code signing

## Today

The Windows installer and the app are signed by the *Build & Release* workflow with a self-signed certificate in the maintainer's name. It proves that the files were not modified, but Windows does not know this certificate: SmartScreen may still warn.

A certificate is generated for each run. To always use the same one, add two secrets to the repository (**Settings › Secrets and variables › Actions**):

- `WINDOWS_SELF_SIGNED_PFX`: the `.pfx` file, in base64;
- `WINDOWS_SELF_SIGNED_PFX_PASSWORD`: its password.

macOS files have an ad-hoc signature. Apple's notarization is a separate, paid service.

## SignPath Foundation

[SignPath Foundation](https://signpath.org/) signs open-source projects for free, with a certificate that Windows trusts. The application of this project is waiting for an answer. Once it is accepted:

1. In SignPath: install its GitHub App on `50bvd/clipboardfilter`, create the project `clipboardfilter`, paste `.signpath/artifact-configuration.xml` in its artifact configuration, create the signing policy `release-signing` and an API token.
2. In the repository: add the secret `SIGNPATH_API_TOKEN` and the variable `SIGNPATH_ORGANIZATION_ID`.
3. In `.github/workflows/release.yml`: add the signing step (`signpath/github-action-submit-signing-request`) between the build and the release. The workflow of the 1.x had one: see `.github/workflows/release.yml` at the tag `v1.2.6-beta.1`.
