package com.termux.shared.termux.shell.command.environment;

import android.content.Context;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.os.Build;

import com.termux.shared.logger.Logger;
import com.termux.shared.termux.TermuxConstants;
import com.termux.terminal.RuntimeEnvironment;

/** Android API bridge only. Rust validates and persists the resolver policy. */
final class TermuxNetworkEnvironment {
    private static boolean listening;

    private TermuxNetworkEnvironment() {}

    static synchronized void start(Context context) {
        // Active-network selection is unavailable before Android 6.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return;
        try {
            Context application = context.getApplicationContext();
            ConnectivityManager manager = (ConnectivityManager)
                (application == null ? context : application).getSystemService(Context.CONNECTIVITY_SERVICE);
            if (manager == null) return;
            refresh(manager);
            if (listening) return;
            ConnectivityManager.NetworkCallback callback = new ConnectivityManager.NetworkCallback() {
                @Override public void onAvailable(Network network) { refresh(manager); }
                @Override public void onLost(Network network) { refresh(manager); }
                @Override public void onLinkPropertiesChanged(Network network, LinkProperties properties) {
                    refresh(manager);
                }
            };
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                manager.registerDefaultNetworkCallback(callback);
            } else {
                manager.registerNetworkCallback(new NetworkRequest.Builder()
                    .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).build(), callback);
            }
            listening = true;
        } catch (RuntimeException error) {
            Logger.logWarn("TermuxNetworkEnvironment", "Cannot observe network DNS: " + error.getClass().getSimpleName());
        }
    }

    private static synchronized void refresh(ConnectivityManager manager) {
        try {
            Network active = manager.getActiveNetwork();
            LinkProperties properties = active == null ? null : manager.getLinkProperties(active);
            if (properties == null) return;
            String[] addresses = new String[properties.getDnsServers().size()];
            for (int i = 0; i < addresses.length; i++)
                addresses[i] = properties.getDnsServers().get(i).getHostAddress();
            if (!RuntimeEnvironment.updateDns(TermuxConstants.TERMUX_PREFIX_DIR_PATH, addresses))
                Logger.logWarn("TermuxNetworkEnvironment", "Cannot save current network DNS");
        } catch (RuntimeException error) {
            Logger.logWarn("TermuxNetworkEnvironment", "Cannot refresh network DNS: " + error.getClass().getSimpleName());
        }
    }
}
