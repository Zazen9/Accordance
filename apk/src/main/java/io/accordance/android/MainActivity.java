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

public class MainActivity extends Activity {
    private static final int MICROPHONE = 1;
    private static final int PICK_FILES = 2;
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
        chooseServer();
    }

    private LinearLayout layout() {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setFitsSystemWindows(true);
        setContentView(root);
        return root;
    }

    private void chooseServer() {
        LinearLayout root = layout();
        EditText address = new EditText(this);
        address.setSingleLine();
        address.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        address.setHint("https://your-server.example");
        address.setText(getPreferences(MODE_PRIVATE).getString("server", ""));
        root.addView(address);
        Button open = new Button(this);
        open.setText("Open Accordance server");
        root.addView(open);
        open.setOnClickListener(v -> {
            try {
                URI url = new URI(address.getText().toString().trim());
                String path = url.getRawPath();
                if (origin(url) == null || !(path.isEmpty() || path.equals("/"))
                        || url.getRawQuery() != null || url.getRawFragment() != null) {
                    throw new IllegalArgumentException();
                }
                server = origin(url);
                getPreferences(MODE_PRIVATE).edit().putString("server", server).apply();
                openServer();
            } catch (URISyntaxException | IllegalArgumentException invalid) {
                address.setError("Enter the server’s HTTPS address, including its port if needed.");
            }
        });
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
