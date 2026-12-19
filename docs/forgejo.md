# Pull requests on a Forgejo server

Polaris works with pull requests on GitHub (through `gh`) and on Forgejo or Gitea servers (through the Forgejo CLI, `fj`). This page covers setting up Forgejo. How it works inside Polaris is under _Pull requests_ in [`rust/README.md`](../rust/README.md#pull-requests).

## What you need

- `git` and `curl`.
- `fj`, the Forgejo CLI ([forgejo-cli](https://codeberg.org/forgejo-contrib/forgejo-cli), version 0.7.0 or later).
- An account on the server.

Below, `git.example.com` stands for your server.

## 1. Install `fj`

On Linux (x86_64):

```sh
mkdir -p ~/.local/bin
curl -fsSL https://codeberg.org/forgejo-contrib/forgejo-cli/releases/download/v0.7.0/forgejo-cli-x86_64-linux.tar.gz | tar -xz -C ~/.local/bin fj
fj --version
```

`~/.local/bin` has to be on your `PATH`. For other systems, see the forgejo-cli releases page.

## 2. Sign in

If the server's admin gave you an OAuth client id for `fj` (it is public, not a secret), save it first:

```sh
mkdir -p ~/.config/forgejo-cli
printf 'git.example.com <client-id>\n' >> ~/.config/forgejo-cli/client_ids
```

Then sign in. A browser opens; approve the `fj-cli` app as yourself:

```sh
fj -H git.example.com auth login
fj -H git.example.com whoami
```

**No browser, or OAuth fails:** make a token for your own user at `https://git.example.com/user/settings/applications`. Give it read and write access to _repository_ and _issue_, and read access to _user_. Then run:

```sh
fj -H git.example.com auth add-token
```

`fj` saves the sign-in in `~/.local/share/forgejo-cli/keys.json`. Polaris reads the token from that file and never writes to it. Don't share or commit the file.

## 3. Clone over HTTPS

Polaris links a project to the server through its `origin` remote:

```sh
git clone https://git.example.com/owner/name.git
```

SSH remotes (`git@git.example.com:owner/name.git`) are recognized too. Over HTTPS, pushes from the _New pull request_ dialog and _Check out_ use git's own sign-in if it has one that works, else your `fj` sign-in, so there is nothing more to set up. The token is given to git for that one command and only for that server; it is not saved anywhere. SSH remotes use your SSH key. `git push` in a terminal still needs a sign-in of its own (a credential helper, with a token as the password).

## 4. Use it in Polaris

Open the folder as a project in Polaris (or clone it from _Add project_).

- **Tools → Pull requests** lists the repository's pull requests. You can read them, see the diff, comment, approve, merge, close, reopen and check them out.
- **Pull request** at the top of the project panel opens _New pull request_. The repository is filled in from `origin`, and the button there opens the new pull request on the server.

## If something goes wrong

| Message                                     | Fix                                                                                                                 |
| ------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| "Not signed in to git.example.com"          | Run `fj -H git.example.com auth login`. The host must match your remote exactly, including any port.                |
| "…refused the fj sign-in"                   | The token expired or was revoked. Sign in again.                                                                    |
| The project's pull requests don't show up   | Check that `git remote get-url origin` points at the server, and that `fj auth list` shows that host.              |
| "You cannot push to owner/name"             | Fork the repository on the server, add the fork as a remote (`git remote add fork …`), push your branch, try again. |
| A push fails                                | Check that `fj -H git.example.com whoami` works and that your token may write to the repository. For SSH, check your key. |
