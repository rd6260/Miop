/*
 * The login window for captive portals: a card over Miop with the network's own page in it.
 *
 * Miop starts it with the page to open and sends gamepad buttons as lines on stdin. "names" says
 * what the gamepad calls its select, close, reload and continue buttons. It keeps nothing: cookies
 * and cache live in memory until it closes. It exits when stdin closes.
 */
#include <gio/gunixinputstream.h>
#include <gtk/gtk.h>
#include <webkit/webkit.h>

#define KEY_ROWS 5
#define KEY_COLS 10

static GtkWidget *window, *card, *host, *spinner, *trust, *hints, *board;
static GtkWidget *keys[KEY_ROWS][KEY_COLS];
static WebKitWebView *view;
static WebKitNetworkSession *session;
static WebKitInputMethodContext *input;
static GTlsCertificate *refused;
static char *refused_host, *start, **names;
static gboolean touch, field, shift, symbols;
static int key_row = 1, key_col;

static const char *LETTERS[] = {"1234567890", "qwertyuiop", "asdfghjkl@", "zxcvbnm._-"};
static const char *SYMBOLS[] = {"1234567890", "!\"#$%&'()*", "+,/:;<=>?@", "[\\]^`{|}~_"};
enum { SHIFT, MODE, SPACE, ERASE, GO, HIDE, ACTIONS };
static const char *NAMES[] = {"Shift", "?123", "Space", "Delete", "Go", "Hide"};

static const char *MOVE =
	"(dir => {"
	" const shown = e => { const r = e.getBoundingClientRect(), s = getComputedStyle(e);"
	"  return r.width > 3 && r.height > 3 && s.visibility !== 'hidden' && s.opacity !== '0' && !e.disabled; };"
	" const all = [...document.querySelectorAll('a[href],button,input:not([type=hidden]),select,textarea,summary,"
	"[role=button],[role=link],[role=checkbox],[onclick],[tabindex]:not([tabindex=\"-1\"])')].filter(shown);"
	" for (const l of document.querySelectorAll('label')) if (l.control && !shown(l.control) && shown(l)) all.push(l);"
	" const now = document.activeElement, box = e => e.getBoundingClientRect();"
	" const down = dir === 'down' || dir === 'right', flat = dir === 'left' || dir === 'right';"
	" let best = null, least = Infinity;"
	" if (all.includes(now)) {"
	"  const a = box(now);"
	"  for (const e of all) { if (e === now) continue;"
	"   const b = box(e), right = b.left - a.right, left = a.left - b.right, below = b.top - a.bottom, above = a.top - b.bottom;"
	"   const along = {up: above, down: below, left, right}[dir];"
	"   const across = Math.max(0, ...(flat ? [below, above] : [left, right]));"
	"   if (along < -4 || (flat && across > 0)) continue;"
	"   const offset = flat ? Math.abs(b.top - a.top) : Math.abs(b.left - a.left);"
	"   const far = along + across * 2 + offset / 100;"
	"   if (far < least) { least = far; best = e; } }"
	" } else best = all.find(e => box(e).bottom > 0 && box(e).top < innerHeight) || all[0] || null;"
	" if (best && Math.abs(box(best).top - innerHeight / 2) < innerHeight * 1.2) {"
	"  if (best.tabIndex < 0) best.tabIndex = 0;"
	"  best.focus({focusVisible: true, preventScroll: true}); best.scrollIntoView({block: 'nearest', behavior: 'smooth'});"
	" } else scrollBy({[flat ? 'left' : 'top']: (down ? 1 : -1) * innerHeight * 0.4, behavior: 'smooth'});"
	"})('%s')";

static const char *PRESS =
	"(() => { const e = document.activeElement;"
	" if (!e || e === document.body) return '';"
	" if (e.tagName === 'SELECT') { e.selectedIndex = (e.selectedIndex + 1) % e.length;"
	"  e.dispatchEvent(new Event('input', {bubbles: true})); e.dispatchEvent(new Event('change', {bubbles: true})); return ''; }"
	" if (e.isContentEditable || e.tagName === 'TEXTAREA' || (e.tagName === 'INPUT' &&"
	"  !/^(button|submit|reset|checkbox|radio|image|file|range|color)$/.test(e.type))) return 'field';"
	" e.click(); return ''; })()";

static const char *SUBMIT =
	"(() => { const e = document.activeElement, f = e && e.form; if (!f) return;"
	" const b = f.querySelector('[type=submit],button:not([type])'); b ? b.click() : f.requestSubmit(); })()";

static const char *SHOW_FIELD = "document.activeElement && document.activeElement.scrollIntoView({block: 'center'})";

static const char *NOTICE =
	"<!doctype html><meta name=viewport content='width=device-width'><style>body{font:18px sans-serif;background:%s;"
	"color:%s;display:grid;place-content:center;height:90vh;margin:0;text-align:center;gap:12px}h1{font-size:26px;margin:0}"
	"p{margin:0;opacity:.75;max-width:34em}</style><h1>%s</h1><p>%s</p>";

static char *surface = "#16191f", *text = "#f1eff4", *accent = "#5ec4cf", *on_accent = "#06282c";
static double scale = 1.0;

/* The input method only tells whether a text field has the focus, and types for the on-screen keyboard. */
typedef struct {
	WebKitInputMethodContext parent;
} PortalInput;
typedef struct {
	WebKitInputMethodContextClass parent;
} PortalInputClass;
GType portal_input_get_type(void);
G_DEFINE_TYPE(PortalInput, portal_input, WEBKIT_TYPE_INPUT_METHOD_CONTEXT)

static void
field_focused(WebKitInputMethodContext *context)
{
	field = TRUE;
}

static void
field_left(WebKitInputMethodContext *context)
{
	field = FALSE;
}

static void
portal_input_class_init(PortalInputClass *class)
{
	WebKitInputMethodContextClass *parent = WEBKIT_INPUT_METHOD_CONTEXT_CLASS(class);
	parent->notify_focus_in = field_focused;
	parent->notify_focus_out = field_left;
}

static void
portal_input_init(PortalInput *self)
{
}

static void
run(const char *script)
{
	webkit_web_view_evaluate_javascript(view, script, -1, "miop", NULL, NULL, NULL, NULL);
}

static void
quit(void)
{
	exit(0);
}

static void
label_hints(void)
{
	if (!names)
		return;
	g_autofree char *label = NULL;
	if (gtk_widget_get_visible(board))
		label = g_strdup_printf("%s Type   %s Delete   %s Space   %s Hide", names[0], names[2], names[3], names[1]);
	else if (gtk_widget_get_visible(trust))
		label = g_strdup_printf("%s Continue anyway   %s Reload   %s Close", names[3], names[2], names[1]);
	else
		label = g_strdup_printf("%s Select   %s Reload   %s Close", names[0], names[2], names[1]);
	gtk_label_set_text(GTK_LABEL(hints), label);
}

static int
row_len(int row)
{
	return row == KEY_ROWS - 1 ? ACTIONS : KEY_COLS;
}

static void
label_keys(void)
{
	for (int r = 0; r < KEY_ROWS - 1; r++) {
		for (int c = 0; c < KEY_COLS; c++) {
			char label[2] = {(symbols ? SYMBOLS : LETTERS)[r][c], 0};
			if (shift && !symbols)
				label[0] = g_ascii_toupper(label[0]);
			gtk_button_set_label(GTK_BUTTON(keys[r][c]), label);
		}
	}
	gtk_button_set_label(GTK_BUTTON(keys[KEY_ROWS - 1][MODE]), symbols ? "abc" : NAMES[MODE]);
	for (int r = 0; r < KEY_ROWS; r++) {
		for (int c = 0; c < row_len(r); c++) {
			gboolean here = !touch && r == key_row && c == key_col;
			gboolean held = r == KEY_ROWS - 1 && c == SHIFT && shift;
			const char *classes[] = {"key", here ? "here" : held ? "held" : NULL, NULL};
			gtk_widget_set_css_classes(keys[r][c], classes);
		}
	}
}

static void
show_board(gboolean on)
{
	if (gtk_widget_get_visible(board) == on)
		return;
	gtk_widget_set_visible(board, on);
	label_hints();
	if (on) {
		label_keys();
		run(SHOW_FIELD);
	}
}

static void
type_key(int row, int col)
{
	if (row < KEY_ROWS - 1) {
		g_signal_emit_by_name(input, "committed", gtk_button_get_label(GTK_BUTTON(keys[row][col])));
		shift = FALSE;
	} else if (col == SHIFT) {
		shift = !shift;
	} else if (col == MODE) {
		symbols = !symbols;
	} else if (col == SPACE) {
		g_signal_emit_by_name(input, "committed", " ");
	} else if (col == ERASE) {
		g_signal_emit_by_name(input, "delete-surrounding", -1, 1u);
	} else if (col == GO) {
		show_board(FALSE);
		run(SUBMIT);
	} else {
		show_board(FALSE);
	}
	label_keys();
}

static void
key_clicked(GtkButton *button, gpointer at)
{
	type_key(GPOINTER_TO_INT(at) / KEY_COLS, GPOINTER_TO_INT(at) % KEY_COLS);
}

static GtkWidget *
make_board(void)
{
	GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
	gtk_widget_add_css_class(box, "board");
	for (int r = 0; r < KEY_ROWS; r++) {
		GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
		gtk_box_set_homogeneous(GTK_BOX(row), TRUE);
		for (int c = 0; c < row_len(r); c++) {
			GtkWidget *key = gtk_button_new_with_label(r == KEY_ROWS - 1 ? NAMES[c] : "");
			gtk_widget_set_focusable(key, FALSE);
			g_signal_connect(key, "clicked", G_CALLBACK(key_clicked), GINT_TO_POINTER(r * KEY_COLS + c));
			gtk_box_append(GTK_BOX(row), key);
			keys[r][c] = key;
		}
		gtk_box_append(GTK_BOX(box), row);
	}
	gtk_widget_set_visible(box, FALSE);
	return box;
}

static void
board_move(int rows, int cols)
{
	int old = row_len(key_row);
	key_row = CLAMP(key_row + rows, 0, KEY_ROWS - 1);
	if (row_len(key_row) != old)
		key_col = key_col * row_len(key_row) / old;
	key_col = CLAMP(key_col + cols, 0, row_len(key_row) - 1);
	label_keys();
}

static void
pressed(GObject *source, GAsyncResult *result, gpointer data)
{
	g_autoptr(GError) error = NULL;
	g_autoptr(JSCValue) value = webkit_web_view_evaluate_javascript_finish(view, result, &error);
	g_autofree char *kind = value ? jsc_value_to_string(value) : NULL;
	if (g_strcmp0(kind, "field") == 0 || (field && g_strcmp0(kind, "") != 0))
		show_board(TRUE);
}

static void
reload(void)
{
	webkit_web_view_load_uri(view, start);
}

static void
trust_host(void)
{
	if (!refused)
		return;
	webkit_network_session_allow_tls_certificate_for_host(session, refused, refused_host);
	g_clear_object(&refused);
	gtk_widget_set_visible(trust, FALSE);
	label_hints();
	reload();
}

static void
pad(const char *button)
{
	gboolean typing = gtk_widget_get_visible(board);
	if (g_str_has_prefix(button, "names ")) {
		g_auto(GStrv) given = g_strsplit(button + strlen("names "), " ", -1);
		if (g_strv_length(given) == 4) {
			g_strfreev(names);
			names = g_steal_pointer(&given);
			label_hints();
		}
		return;
	}
	touch = FALSE;
	gtk_widget_set_visible(hints, names != NULL);
	gtk_widget_grab_focus(GTK_WIDGET(view));
	if (g_str_equal(button, "close")) {
		quit();
	} else if (g_str_equal(button, "b")) {
		typing ? show_board(FALSE) : quit();
	} else if (typing) {
		if (g_str_equal(button, "a"))
			type_key(key_row, key_col);
		else if (g_str_equal(button, "x"))
			type_key(KEY_ROWS - 1, ERASE);
		else if (g_str_equal(button, "y"))
			type_key(KEY_ROWS - 1, SPACE);
		else if (g_str_equal(button, "start"))
			type_key(KEY_ROWS - 1, GO);
		else
			board_move(g_str_equal(button, "down") - g_str_equal(button, "up"),
				   g_str_equal(button, "right") - g_str_equal(button, "left"));
	} else if (g_str_equal(button, "a")) {
		webkit_web_view_evaluate_javascript(view, PRESS, -1, "miop", NULL, NULL, pressed, NULL);
	} else if (g_str_equal(button, "x")) {
		reload();
	} else if (g_str_equal(button, "y")) {
		trust_host();
	} else if (g_str_equal(button, "up") || g_str_equal(button, "down") || g_str_equal(button, "left") ||
		   g_str_equal(button, "right")) {
		g_autofree char *script = g_strdup_printf(MOVE, button);
		run(script);
	}
}

static void
line_read(GObject *source, GAsyncResult *result, gpointer data)
{
	GDataInputStream *in = G_DATA_INPUT_STREAM(source);
	g_autofree char *line = g_data_input_stream_read_line_finish(in, result, NULL, NULL);
	if (!line)
		quit();
	pad(g_strstrip(line));
	g_data_input_stream_read_line_async(in, G_PRIORITY_DEFAULT, NULL, line_read, NULL);
}

static gboolean
after_touch(gpointer data)
{
	show_board(field);
	return G_SOURCE_REMOVE;
}

static gboolean
any_event(GtkEventControllerLegacy *controller, GdkEvent *event, gpointer data)
{
	switch (gdk_event_get_event_type(event)) {
	case GDK_TOUCH_BEGIN:
		touch = TRUE;
		gtk_widget_set_visible(hints, FALSE);
		break;
	case GDK_TOUCH_END: {
		double x, y;
		graphene_point_t at;
		gdk_event_get_position(event, &x, &y);
		if (gtk_widget_compute_point(window, GTK_WIDGET(view), &GRAPHENE_POINT_INIT(x, y), &at) &&
		    gtk_widget_contains(GTK_WIDGET(view), at.x, at.y))
			g_timeout_add(150, after_touch, NULL);
		break;
	}
	case GDK_BUTTON_PRESS:
		gtk_widget_set_visible(hints, FALSE);
		break;
	default:
		break;
	}
	return GDK_EVENT_PROPAGATE;
}

static gboolean
key_pressed(GtkEventControllerKey *controller, guint key, guint code, GdkModifierType state, gpointer data)
{
	gboolean typing = gtk_widget_get_visible(board);
	show_board(FALSE);
	if (key != GDK_KEY_Escape)
		return GDK_EVENT_PROPAGATE;
	if (!typing)
		quit();
	return GDK_EVENT_STOP;
}

static void
notice(const char *title, const char *body)
{
	g_autofree char *html = g_markup_printf_escaped(NOTICE, surface, text, title, body);
	webkit_web_view_load_alternate_html(view, html, start, NULL);
}

static void
load_changed(WebKitWebView *web, WebKitLoadEvent event, gpointer data)
{
	gboolean busy = event != WEBKIT_LOAD_FINISHED;
	gtk_widget_set_visible(spinner, busy);
	gtk_spinner_set_spinning(GTK_SPINNER(spinner), busy);
	if (event == WEBKIT_LOAD_STARTED)
		show_board(FALSE);
	if (event == WEBKIT_LOAD_COMMITTED) {
		const char *uri = webkit_web_view_get_uri(view);
		g_autoptr(GUri) parsed = uri ? g_uri_parse(uri, G_URI_FLAGS_NONE, NULL) : NULL;
		const char *name = parsed ? g_uri_get_host(parsed) : NULL;
		gtk_label_set_text(GTK_LABEL(host), name ? name : "");
	}
}

static gboolean
load_failed(WebKitWebView *web, WebKitLoadEvent event, char *uri, GError *error, gpointer data)
{
	if (g_error_matches(error, WEBKIT_NETWORK_ERROR, WEBKIT_NETWORK_ERROR_CANCELLED) ||
	    g_error_matches(error, WEBKIT_POLICY_ERROR, WEBKIT_POLICY_ERROR_FRAME_LOAD_INTERRUPTED_BY_POLICY_CHANGE))
		return TRUE;
	notice("The login page did not open", "The network may be slow. Try Reload.");
	return TRUE;
}

static gboolean
tls_failed(WebKitWebView *web, char *uri, GTlsCertificate *certificate, GTlsCertificateFlags errors, gpointer data)
{
	g_autoptr(GUri) parsed = g_uri_parse(uri, G_URI_FLAGS_NONE, NULL);
	g_set_object(&refused, certificate);
	g_free(refused_host);
	refused_host = g_strdup(parsed ? g_uri_get_host(parsed) : "");
	gtk_widget_set_visible(trust, TRUE);
	label_hints();
	g_autofree char *body = g_strdup_printf("The certificate of %s is not valid, so others on this network could "
						"read what you type. Continue only if you trust this network.", refused_host);
	notice("This page may not be safe", body);
	return TRUE;
}

static gboolean
decide(WebKitWebView *web, WebKitPolicyDecision *decision, WebKitPolicyDecisionType type, gpointer data)
{
	if (type == WEBKIT_POLICY_DECISION_TYPE_RESPONSE) {
		WebKitResponsePolicyDecision *response = WEBKIT_RESPONSE_POLICY_DECISION(decision);
		if (webkit_response_policy_decision_is_mime_type_supported(response))
			return FALSE;
		webkit_policy_decision_ignore(decision);
		return TRUE;
	}
	WebKitNavigationAction *action =
		webkit_navigation_policy_decision_get_navigation_action(WEBKIT_NAVIGATION_POLICY_DECISION(decision));
	WebKitURIRequest *request = webkit_navigation_action_get_request(action);
	const char *uri = webkit_uri_request_get_uri(request);
	gboolean web_page = g_str_has_prefix(uri, "http://") || g_str_has_prefix(uri, "https://");
	if (type == WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION) {
		if (web_page)
			webkit_web_view_load_request(view, request);
		webkit_policy_decision_ignore(decision);
		return TRUE;
	}
	if (web_page || g_str_has_prefix(uri, "about:") || g_str_has_prefix(uri, "data:") || g_str_has_prefix(uri, "blob:"))
		return FALSE;
	webkit_policy_decision_ignore(decision);
	return TRUE;
}

static gboolean
deny(WebKitWebView *web, WebKitPermissionRequest *request, gpointer data)
{
	webkit_permission_request_deny(request);
	return TRUE;
}

static gboolean
no_menu(WebKitWebView *web, WebKitContextMenu *menu, WebKitHitTestResult *hit, gpointer data)
{
	return TRUE;
}

static void
no_download(WebKitNetworkSession *from, WebKitDownload *download, gpointer data)
{
	webkit_download_cancel(download);
}

static GtkWidget *
make_view(void)
{
	session = webkit_network_session_new_ephemeral();
	g_signal_connect(session, "download-started", G_CALLBACK(no_download), NULL);
	WebKitSettings *settings = webkit_settings_new_with_settings(
		"enable-webgl", FALSE, "enable-media", FALSE, "enable-webaudio", FALSE, "enable-page-cache", FALSE,
		"enable-back-forward-navigation-gestures", FALSE, "javascript-can-open-windows-automatically", FALSE, NULL);
	WebKitUserContentManager *content = webkit_user_content_manager_new();
	g_autofree char *ring = g_strdup_printf(
		":focus-visible{outline:4px solid %s!important;outline-offset:3px!important}", accent);
	g_autoptr(WebKitUserStyleSheet) sheet = webkit_user_style_sheet_new(
		ring, WEBKIT_USER_CONTENT_INJECT_ALL_FRAMES, WEBKIT_USER_STYLE_LEVEL_USER, NULL, NULL);
	webkit_user_content_manager_add_style_sheet(content, sheet);
	view = g_object_new(WEBKIT_TYPE_WEB_VIEW, "network-session", session, "settings", settings,
			    "user-content-manager", content, "zoom-level", scale, "hexpand", TRUE, "vexpand", TRUE, NULL);
	input = g_object_new(portal_input_get_type(), NULL);
	webkit_web_view_set_input_method_context(view, input);
	g_signal_connect(view, "load-changed", G_CALLBACK(load_changed), NULL);
	g_signal_connect(view, "load-failed", G_CALLBACK(load_failed), NULL);
	g_signal_connect(view, "load-failed-with-tls-errors", G_CALLBACK(tls_failed), NULL);
	g_signal_connect(view, "decide-policy", G_CALLBACK(decide), NULL);
	g_signal_connect(view, "permission-request", G_CALLBACK(deny), NULL);
	g_signal_connect(view, "context-menu", G_CALLBACK(no_menu), NULL);
	return GTK_WIDGET(view);
}

static GtkWidget *
bar_button(const char *label, GCallback clicked)
{
	GtkWidget *button = gtk_button_new_with_label(label);
	gtk_widget_add_css_class(button, "bar");
	gtk_widget_set_focusable(button, FALSE);
	g_signal_connect(button, "clicked", clicked, NULL);
	return button;
}

static GtkWidget *
make_bar(void)
{
	GtkWidget *bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0), *names = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
	GtkWidget *title = gtk_label_new("Log in to the network");
	gtk_widget_add_css_class(bar, "head");
	gtk_widget_add_css_class(title, "title");
	host = gtk_label_new("");
	gtk_widget_add_css_class(host, "dim");
	gtk_widget_set_halign(title, GTK_ALIGN_START);
	gtk_widget_set_halign(host, GTK_ALIGN_START);
	gtk_label_set_ellipsize(GTK_LABEL(host), PANGO_ELLIPSIZE_MIDDLE);
	gtk_box_append(GTK_BOX(names), title);
	gtk_box_append(GTK_BOX(names), host);
	gtk_widget_set_hexpand(names, TRUE);
	gtk_box_append(GTK_BOX(bar), names);
	hints = gtk_label_new("");
	gtk_widget_add_css_class(hints, "dim");
	gtk_widget_set_visible(hints, FALSE);
	gtk_box_append(GTK_BOX(bar), hints);
	spinner = gtk_spinner_new();
	gtk_box_append(GTK_BOX(bar), spinner);
	trust = bar_button("Continue anyway", G_CALLBACK(trust_host));
	gtk_widget_set_visible(trust, FALSE);
	gtk_box_append(GTK_BOX(bar), trust);
	gtk_box_append(GTK_BOX(bar), bar_button("Reload", G_CALLBACK(reload)));
	gtk_box_append(GTK_BOX(bar), bar_button("Close", G_CALLBACK(quit)));
	return bar;
}

static void
make_css(void)
{
	int s = (int) (100 * scale);
	g_autofree char *css = g_strdup_printf(
		"window{background:rgba(4,5,8,.72);color:%2$s;font-size:%4$dpx;}"
		".card{background:%1$s;border-radius:%5$dpx;}"
		".head{padding:%6$dpx %5$dpx;border-spacing:%6$dpx;}"
		".title{font-size:%5$dpx;font-weight:700;}.dim{color:alpha(%2$s,.65);}"
		"button{background:alpha(%2$s,.1);color:%2$s;border:none;box-shadow:none;text-shadow:none;outline:none;"
		"border-radius:%6$dpx;font-weight:600;}button:active,button.held{background:alpha(%2$s,.28);}"
		"button.here{background:%3$s;color:%12$s;}"
		".bar{padding:%7$dpx %5$dpx;min-height:%8$dpx;}"
		".board{padding:%7$dpx;}.key{margin:%9$dpx;min-height:%10$dpx;font-size:%11$dpx;padding:0;}",
		surface, text, accent, s * 16 / 100, s * 22 / 100, s * 14 / 100, s * 8 / 100, s * 30 / 100, s * 4 / 100,
		s * 50 / 100, s * 20 / 100, on_accent);
	g_autoptr(GtkCssProvider) provider = gtk_css_provider_new();
	gtk_css_provider_load_from_string(provider, css);
	gtk_style_context_add_provider_for_display(gdk_display_get_default(), GTK_STYLE_PROVIDER(provider),
						   GTK_STYLE_PROVIDER_PRIORITY_USER);
}

int
main(int argc, char **argv)
{
	GOptionEntry options[] = {
		{"scale", 0, 0, G_OPTION_ARG_DOUBLE, &scale, "Interface scale", "F"},
		{"surface", 0, 0, G_OPTION_ARG_STRING, &surface, "Card colour", "#RRGGBB"},
		{"text", 0, 0, G_OPTION_ARG_STRING, &text, "Text colour", "#RRGGBB"},
		{"accent", 0, 0, G_OPTION_ARG_STRING, &accent, "Highlight colour", "#RRGGBB"},
		{"on-accent", 0, 0, G_OPTION_ARG_STRING, &on_accent, "Text on the highlight", "#RRGGBB"},
		{NULL},
	};
	g_autoptr(GError) error = NULL;
	g_autoptr(GOptionContext) context = g_option_context_new("URL");
	g_option_context_add_main_entries(context, options, NULL);
	if (!g_option_context_parse(context, &argc, &argv, &error) || argc != 2) {
		g_printerr("miop-portal: %s\n", error ? error->message : "it needs the page to open");
		return 2;
	}
	start = argv[1];
	if (!g_str_has_prefix(start, "http://") && !g_str_has_prefix(start, "https://")) {
		g_printerr("miop-portal: only web pages can be opened\n");
		return 2;
	}
	scale = CLAMP(scale, 0.5, 4.0);
	gtk_init();
	make_css();

	window = gtk_window_new();
	gtk_window_set_title(GTK_WINDOW(window), "Log in to the network");
	gtk_window_set_decorated(GTK_WINDOW(window), FALSE);
	card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
	gtk_widget_add_css_class(card, "card");
	gtk_widget_set_overflow(card, GTK_OVERFLOW_HIDDEN);
	gtk_box_append(GTK_BOX(card), make_bar());
	gtk_box_append(GTK_BOX(card), make_view());
	board = make_board();
	gtk_box_append(GTK_BOX(card), board);

	g_autoptr(GdkMonitor) monitor = g_list_model_get_item(gdk_display_get_monitors(gdk_display_get_default()), 0);
	GdkRectangle screen = {0, 0, 1280, 720};
	if (monitor)
		gdk_monitor_get_geometry(monitor, &screen);
	gtk_widget_set_margin_start(card, screen.width * 8 / 100);
	gtk_widget_set_margin_end(card, screen.width * 8 / 100);
	gtk_widget_set_margin_top(card, screen.height * 6 / 100);
	gtk_widget_set_margin_bottom(card, screen.height * 6 / 100);
	gtk_window_set_child(GTK_WINDOW(window), card);

	GtkEventController *events = gtk_event_controller_legacy_new(), *typed = gtk_event_controller_key_new();
	gtk_event_controller_set_propagation_phase(events, GTK_PHASE_CAPTURE);
	gtk_event_controller_set_propagation_phase(typed, GTK_PHASE_CAPTURE);
	g_signal_connect(events, "event", G_CALLBACK(any_event), NULL);
	g_signal_connect(typed, "key-pressed", G_CALLBACK(key_pressed), NULL);
	gtk_widget_add_controller(window, events);
	gtk_widget_add_controller(window, typed);
	g_signal_connect(window, "close-request", G_CALLBACK(quit), NULL);

	GDataInputStream *in = g_data_input_stream_new(g_unix_input_stream_new(0, FALSE));
	g_data_input_stream_read_line_async(in, G_PRIORITY_DEFAULT, NULL, line_read, NULL);
	gtk_window_fullscreen(GTK_WINDOW(window));
	gtk_window_present(GTK_WINDOW(window));
	gtk_widget_grab_focus(GTK_WIDGET(view));
	reload();
	g_main_loop_run(g_main_loop_new(NULL, FALSE));
	return 0;
}
