# Office panel

A side panel in Excel, Word and PowerPoint that shows the open file's versions and changes, names versions and saves old ones as copies. Sheetlog must be running on the same computer. It needs a server, because Office only loads panels from an HTTPS address.

```
Office panel --encrypted--> relay on your server --encrypted--> Sheetlog
```

- It is off until you connect it in Settings. Connecting creates a private 160-bit code, which you paste into the panel once in each Office app. Disconnecting makes that code stop working.
- The relay can see addresses, timing, message sizes, how many panels are open and roughly when you save. It can't read, change or replay messages. It can hold them back or disconnect you.
- The panel can't replace files, delete history or change folders. It asks Office for permission to read documents only, so it can't change the open file. That is also why it can jump to a cell or a slide, but not to a place in a Word document.
- **The encryption has not been independently reviewed yet.** Until it has, use the panel only with files you don't mind others seeing.
- A panel can only see versions of files it opens by their full path. While it is connected, someone with the code can still see, name and save copies of the versions of any file whose location they know or guess.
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

## Add the panel on a Mac

Save the add-in file where each app looks for it, restart the app, then choose Home > Add-ins > Sheetlog. Microsoft describes this method as for testing.

```sh
for app in Excel Word Powerpoint; do
  W=~/Library/Containers/com.microsoft.$app/Data/Documents/wef
  mkdir -p "$W" && curl -fsS https://sheetlog.stanleyowen.com/manifest.xml -o "$W/sheetlog.xml"
done
```

Then in Sheetlog, open Settings, click Connect under Office panel, and copy the code into the panel.

Sheetlog connects to `sheetlog.stanleyowen.com` unless you enter your own server under **Advanced** there. The default is `PANEL_SERVER` in `ui/src/App.tsx`. The add-in file must come from the same server. Opened in an ordinary browser, the server's page only explains what it is and never connects.
