# Keep Android entry points for this app.
-keep class dev.wolremote.MainActivity { *; }
-keep class dev.wolremote.WolVpnService { *; }
-keep class dev.wolremote.WolDocumentsProvider { *; }

# Modern JSch fork (com.github.mwiede:jsch) loads ciphers, KEX, signatures and
# KeyPair implementations dynamically via Class.forName.
-keep class com.jcraft.jsch.** { *; }
-dontwarn com.jcraft.jzlib.**
-dontwarn org.bouncycastle.**
-dontwarn org.ietf.jgss.**
-dontwarn org.newsclub.**
-dontwarn org.conscrypt.**
-dontwarn org.openjsse.**
-dontwarn com.sun.jna.**
-dontwarn org.apache.logging.log4j.**
-dontwarn org.slf4j.**

# ZXing QR encoder.
-keep class com.google.zxing.** { *; }

# Compile-only nullability annotations.
-dontwarn org.jetbrains.annotations.**
