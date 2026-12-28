// A plain window for the assistant's chat page. Links and other sites are not
// followed, and nothing is saved. The "talk" action works like the page's button.
import Gio from "gi://Gio";
import GLib from "gi://GLib";
import Gtk from "gi://Gtk?version=4.0";
import WebKit from "gi://WebKit?version=6.0";

const [address, keyFile, wish] = ARGV;
const key = new TextDecoder().decode(GLib.file_get_contents(keyFile)[1]);
const app = new Gtk.Application({ application_id: "org.a1990.Assistant" });

let view;

const talk = new Gio.SimpleAction({ name: "talk" });
talk.connect("activate", () => {
  app.active_window?.present();
  view?.evaluate_javascript("toggleTalk()", -1, null, null, null, null);
});
app.add_action(talk);

app.connect("activate", () => {
  if (app.active_window) {
    app.active_window.present();
    return;
  }
  view = new WebKit.WebView({ network_session: WebKit.NetworkSession.new_ephemeral() });
  view.connect("decide-policy", (_view, decision, type) => {
    if (type === WebKit.PolicyDecisionType.RESPONSE) return false;
    if (decision.get_navigation_action().get_request().get_uri().startsWith(address)) return false;
    decision.ignore();
    return true;
  });
  view.load_uri(`${address}#${key}${wish ? `&${wish}` : ""}`);
  new Gtk.ApplicationWindow({
    application: app,
    title: "Assistant",
    default_width: 820,
    default_height: 860,
    child: view,
  }).present();
});

app.run([]);
