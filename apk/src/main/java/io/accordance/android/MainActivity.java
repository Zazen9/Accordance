package io.accordance.android;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.Intent;
import android.content.ActivityNotFoundException;
import android.net.Uri;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.os.SystemClock;
import android.text.InputType;
import android.webkit.PermissionRequest;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;

import java.net.URI;
import java.net.URISyntaxException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.TreeSet;

public class MainActivity extends Activity {
    private static final int MICROPHONE = 1;
    private static final int PICK_FILES = 2;
    private static final long REFRESH_AFTER_BACKGROUND_MS = 60_000L;
    private long stoppedAt = -1;
    private ValueCallback<Uri[]> fileResult;
    private boolean pickingFiles;
    private WebView web;
    private String server;
    private PermissionRequest pending;
    private AlertDialog prompt;
    private boolean awaitingAndroidPermission;

    @Override
    public void onCreate(Bundle state) {
        super.onCreate(state);
        server = getPreferences(MODE_PRIVATE).getString("server", null);
        if (server == null || (state != null && state.getBoolean("choosingServer"))) {
            chooseServer();
        } else {
            openServer();
        }
    }

    @Override
    protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        state.putBoolean("choosingServer", web == null);
    }

    @Override
    protected void onStop() {
        super.onStop();
        // A document picker or Android permission result belongs to the current page.
        stoppedAt = web != null && !pickingFiles && !awaitingAndroidPermission
                ? SystemClock.elapsedRealtime() : -1;
    }

    @Override
    protected void onRestart() {
        super.onRestart();
        if (stoppedAt >= 0 && web != null
                && SystemClock.elapsedRealtime() - stoppedAt >= REFRESH_AFTER_BACKGROUND_MS) {
            // Start at the selected server's root so its normal saved-session flow runs.
            closeServer();
            openServer();
        }
        stoppedAt = -1;
    }

    private TreeSet<String> savedServers() {
        TreeSet<String> addresses = new TreeSet<>(getPreferences(MODE_PRIVATE)
                .getStringSet("servers", java.util.Collections.emptySet()));
        // Older installations stored just the last selected address.
        if (server != null) addresses.add(server);
        return addresses;
    }

    private void selectServer(String address) {
        if (web != null && address.equals(server)) return;
        TreeSet<String> addresses = savedServers();
        addresses.add(address);
        closeServer();
        server = address;
        getPreferences(MODE_PRIVATE).edit().putString("server", server)
                .putStringSet("servers", addresses).apply();
        openServer();
    }

    private void switchServer() {
        String[] addresses = savedServers().toArray(new String[0]);
        new AlertDialog.Builder(this)
                .setTitle("Switch server")
                .setSingleChoiceItems(addresses, Arrays.asList(addresses).indexOf(server),
                        (dialog, index) -> {
                            dialog.dismiss();
                            selectServer(addresses[index]);
                        })
                .setNeutralButton("Add server", (dialog, which) -> {
                    EditText address = addressField();
                    AlertDialog add = new AlertDialog.Builder(this)
                            .setTitle("Add server").setView(address)
                            .setNegativeButton("Cancel", null)
                            .setPositiveButton("Open", null).create();
                    add.show();
                    add.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(v -> {
                        if (openAddress(address)) add.dismiss();
                    });
                })
                .setNegativeButton("Cancel", null).show();
    }

    private LinearLayout layout() {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setFitsSystemWindows(true);
        setContentView(root);
        return root;
    }

    private EditText addressField() {
        EditText address = new EditText(this);
        address.setSingleLine();
        address.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        address.setHint("https://your-server.example");
        return address;
    }

    private void chooseServer() {
        LinearLayout root = layout();
        EditText address = addressField();
        address.setText(getPreferences(MODE_PRIVATE).getString("server", ""));
        root.addView(address);
        Button open = new Button(this);
        open.setText("Open Accordance server");
        root.addView(open);
        open.setOnClickListener(v -> openAddress(address));
        if (server != null) addSwitchButton(root);
    }

    private boolean openAddress(EditText address) {
        try {
            URI url = new URI(address.getText().toString().trim());
            String target = origin(url);
            String path = url.getRawPath();
            if (target == null || !(path.isEmpty() || path.equals("/"))
                    || url.getRawQuery() != null || url.getRawFragment() != null) {
                throw new IllegalArgumentException();
            }
            selectServer(target);
            return true;
        } catch (URISyntaxException | IllegalArgumentException invalid) {
            address.setError("Enter the server’s HTTPS address, including its port if needed.");
            return false;
        }
    }

    private void addSwitchButton(LinearLayout root) {
        Button button = new Button(this);
        button.setAllCaps(false);
        button.setText("Switch server · " + Uri.parse(server).getAuthority());
        button.setOnClickListener(v -> switchServer());
        root.addView(button);
    }

    private static String origin(URI uri) {
        if (!"https".equalsIgnoreCase(uri.getScheme()) || uri.getHost() == null
                || uri.getUserInfo() != null || uri.getPort() > 65535) return null;
        int port = uri.getPort();
        return "https://" + uri.getHost().toLowerCase(java.util.Locale.ROOT)
                + (port < 0 || port == 443 ? "" : ":" + port);
    }

    private boolean sameServer(String url) {
        try {
            return server.equals(origin(new URI(url)));
        } catch (URISyntaxException e) {
            return false;
        }
    }

    private void openServer() {
        LinearLayout root = layout();
        addSwitchButton(root);
        web = new WebView(this);
        root.addView(web, -1, -1);
        WebSettings settings = web.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                Uri url = request.getUrl();
                if (!request.isForMainFrame() || sameServer(url.toString())) return false;
                if (request.hasGesture() && "https".equalsIgnoreCase(url.getScheme())) {
                    try {
                        startActivity(new Intent(Intent.ACTION_VIEW, url).addCategory(Intent.CATEGORY_BROWSABLE));
                    } catch (ActivityNotFoundException ignored) {
                        // No browser installed to handle external links.
                    }
                }
                return true;
            }
        });
        web.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> callback,
                                             FileChooserParams params) {
                if (pickingFiles || view.getUrl() == null || !sameServer(view.getUrl())) {
                    callback.onReceiveValue(null);
                    return true;
                }
                Intent pick = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE)
                        .setType("*/*")
                        .putExtra(Intent.EXTRA_ALLOW_MULTIPLE,
                                params.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE);
                try {
                    startActivityForResult(pick, PICK_FILES);
                    pickingFiles = true;
                    fileResult = callback;
                } catch (ActivityNotFoundException ignored) {
                    callback.onReceiveValue(null);
                }
                return true;
            }

            @Override
            public void onPermissionRequest(PermissionRequest request) {
                if (pending != null || awaitingAndroidPermission || !sameServer(request.getOrigin().toString())
                        || !Arrays.asList(request.getResources()).contains(PermissionRequest.RESOURCE_AUDIO_CAPTURE)) {
                    request.deny();
                    return;
                }
                pending = request;
                prompt = new AlertDialog.Builder(MainActivity.this)
                        .setMessage("Allow " + server + " to use your microphone?")
                        .setNegativeButton("Deny", (dialog, which) -> finishPermission(false))
                        .setOnCancelListener(dialog -> finishPermission(false))
                        .setPositiveButton("Allow", (dialog, which) -> {
                            if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
                                finishPermission(true);
                            } else {
                                awaitingAndroidPermission = true;
                                requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO}, MICROPHONE);
                            }
                        }).show();
            }

            @Override
            public void onPermissionRequestCanceled(PermissionRequest request) {
                if (pending == request) {
                    pending = null;
                    if (prompt != null) prompt.dismiss();
                }
            }
        });
        web.loadUrl(server + "/");
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(code, permissions, results);
        if (code == MICROPHONE) {
            awaitingAndroidPermission = false;
            finishPermission(results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED);
        }
    }

    private void finishPermission(boolean allowed) {
        PermissionRequest request = pending;
        pending = null;
        if (request == null) return;
        if (allowed) request.grant(new String[]{PermissionRequest.RESOURCE_AUDIO_CAPTURE});
        else request.deny();
    }

    @Override
    public void onActivityResult(int code, int result, Intent data) {
        super.onActivityResult(code, result, data);
        if (code != PICK_FILES) return;
        pickingFiles = false;
        ValueCallback<Uri[]> callback = fileResult;
        fileResult = null;
        if (callback == null) return;
        ArrayList<Uri> files = new ArrayList<>();
        if (result == RESULT_OK && data != null) {
            ClipData clip = data.getClipData();
            if (clip == null) addDocument(files, data.getData());
            else for (int i = 0; i < clip.getItemCount(); i++) {
                addDocument(files, clip.getItemAt(i).getUri());
            }
        }
        callback.onReceiveValue(files.isEmpty() ? null : files.toArray(new Uri[0]));
    }

    private static void addDocument(ArrayList<Uri> files, Uri uri) {
        if (uri != null && "content".equals(uri.getScheme())) files.add(uri);
    }

    private void closeServer() {
        if (fileResult != null) {
            fileResult.onReceiveValue(null);
            fileResult = null;
        }
        finishPermission(false);
        if (prompt != null) prompt.dismiss();
        if (web != null) {
            ((LinearLayout) web.getParent()).removeView(web);
            web.destroy();
            web = null;
        }
    }

    @SuppressWarnings("deprecation") // Also handles Back on API 26–32.
    @Override
    public void onBackPressed() {
        if (web == null) super.onBackPressed();
        else if (web.canGoBack()) web.goBack();
        else {
            closeServer();
            chooseServer();
        }
    }

    @Override
    public void onDestroy() {
        closeServer();
        super.onDestroy();
    }
}
