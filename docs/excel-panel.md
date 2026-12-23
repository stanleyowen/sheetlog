# Excel panel

A side panel in Excel that shows the open workbook's versions and changes, names versions and saves old ones as copies. Sheetlog must be running on the same computer. It needs a server, because Excel only loads panels from an HTTPS address.

```
Excel panel --encrypted--> relay on your server --encrypted--> Sheetlog
```

- It is off until you connect it in Settings. Connecting creates a private 160-bit code, which you paste into the panel once. Disconnecting makes that code stop working.
- The relay can see addresses, timing and message sizes. It can't read, change or replay messages.
- The panel can't replace files, delete history or change folders.
- **The encryption has not been independently reviewed yet.** Until it has, use the panel only with files you don't mind others seeing.
- While it is connected, anyone with the code can see every version Sheetlog has kept, not only the open workbook.
- Whoever controls the server also serves the panel's code, so they could change it to read what the panel shows. The same goes for Cloudflare, which the server is reached through. Host it yourself or trust who does. The panel also loads Microsoft's `office.js` from Microsoft, which every add-in must.

## Run your own server

Create a tunnel and settings once, then deploy.

```sh
cloudflared tunnel create sheetlog
cloudflared tunnel route dns sheetlog sheetlog.example.com
# on the server:
mkdir -m 700 -p ~/server/sheetlog && cd ~/server/sheetlog
umask 077 && printf 'PUBLIC_URL=https://sheetlog.example.com\nTUNNEL_TOKEN=%s\n' "$(cloudflared tunnel token sheetlog)" > .env
# on your computer:
./apps/relay/deploy/deploy.sh user@server
```

Don't put Cloudflare Access in front of this address: Excel and Sheetlog couldn't sign in to it.

The relay accepts at most 300 connections, 20 from one address (or IPv6 /64) and 40 from one IPv6 /48. A connection that stops reading, sends messages in too many pieces, or doesn't answer pings is dropped. To change the limits, set `MAX_CONNECTIONS`, `MAX_CONNECTIONS_PER_IP` or `MAX_CONNECTIONS_PER_NETWORK` in the server's `.env`. Keep in mind that each connection can use a few hundred KB of the container's 384 MB.

## Add the panel to Excel on a Mac

Save the add-in file where Excel looks for it, restart Excel, then choose Home > Add-ins > Sheetlog. Microsoft describes this method as for testing.

```sh
W=~/Library/Containers/com.microsoft.Excel/Data/Documents/wef
mkdir -p "$W" && curl -fsS https://sheetlog.stanleyowen.com/manifest.xml -o "$W/sheetlog.xml"
```

Then in Sheetlog, open Settings, click Connect under Excel panel, and copy the code into the panel.

Sheetlog connects to `sheetlog.stanleyowen.com` unless you enter your own server under **Advanced** there. The default is `PANEL_SERVER` in `ui/src/App.tsx`. The add-in file must come from the same server. Opened in an ordinary browser, the server's page only explains what it is and never connects.
