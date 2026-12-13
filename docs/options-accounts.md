# Options: Accounts

[← Back to Options](options.md)

The **Accounts** page of **Options** holds your debrid service accounts: Real-Debrid, AllDebrid, Premiumize, TorBox and Mega-Debrid. A debrid service downloads a file host's link with your own paid account and gives MDM a direct link, without the host's waits and speed caps. Open **Downloads → Options** and click the **Accounts** tab (on the second row of tabs). The page itself says it: this support is experimental, built from the services' public API documentation and not yet confirmed with real accounts.

![Options on its Accounts page: debrid service accounts](images/help/options-accounts.webp)
*Accounts: your debrid accounts.*

## Add a Real-Debrid, AllDebrid or other debrid account {#add-account}

**Add...** opens the sign-in:

1. Choose the **Service**.
2. Sign in one of these ways:
   - **Sign in in the browser** (Real-Debrid, AllDebrid and TorBox): MDM shows a code (**Copy code** copies it) and **Open the page** opens the service's page. Type the code there and allow MDM; the window notices on its own.
   - **User name** and **Password**, then **Sign in** (Mega-Debrid). After a few wrong passwords the service blocks the connection for some minutes.
   - Or paste your API token or key, then **Use the token**. **Find my token** opens the service's page that shows it. Premiumize signs in this way only.
3. MDM checks the account and shows its name and whether it is premium. **OK** keeps it.

Every way is explained in [Add your account](debrid.md#add-your-account).

![Adding a debrid account: the service, Sign in in the browser, and the box for an API token](images/help/accounts-add.webp)
*Add...: choose the service, then sign in in the browser or paste a token.*

## The accounts list {#accounts-list}

The list shows each account's **Service**, its **Account** name and its **State** (premium, days left; **signed out: sign in again** when its sign-in can't be read, **in the locked keyring** on Linux when the keyring is locked). The list's order is the order accounts are asked: a link goes through the first account whose service supports its host. **Up** and **Down** change the order; **Remove** takes the selected account off.

## Turn debrid downloads off for a while {#use-accounts}

**Download supported file-host links through these accounts** is on by default. Untick it to download every link straight from its host, with your accounts kept for later.

## Send torrents and magnets to the debrid service {#torrents-to-debrid}

**Send torrents and magnet links to the first account instead of to peers** is off by default. Ticked, a magnet link or a `.torrent` file goes to the first account in the list whose service takes torrents: the service downloads it on its own servers, then MDM downloads its files from the service over HTTP. Your computer never connects to the torrent's peers. See [Torrents through the service](debrid.md#torrents-through-the-service).

![Options, Accounts: Download supported file-host links through these accounts, and Send torrents and magnet links to the first account instead of to peers](images/help/accounts-options.webp)
*Use the accounts for file hosts, and for torrents too if you like.*

## Use your own account only {#your-account}

Use only your own account: sharing an account or its links breaks the services' terms and can get it suspended. Downloads the browser already started stay as they are. The sign-ins are kept in the system's keychain ([Where the sign-in is kept](debrid.md#where-the-sign-in-is-kept)) and never go into an exported settings file.

## Next

- [Options: Sounds →](options-sounds.md)
- [All the Options pages](options.md)
