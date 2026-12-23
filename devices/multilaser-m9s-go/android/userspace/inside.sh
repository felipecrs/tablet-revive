#!/system/bin/sh
# Inside the newer Android's root. Its properties are still the running system's, so the version
# comes from the image's own build.prop.
export PATH=/system/bin ANDROID_ROOT=/system ANDROID_DATA=/data \
	ANDROID_ART_ROOT=/apex/com.android.art ANDROID_I18N_ROOT=/apex/com.android.i18n \
	ANDROID_TZDATA_ROOT=/apex/com.android.tzdata
fail=0
check() { "$@" || { echo "FAILED ($?): $*"; fail=1; }; }

/apex/com.android.runtime/bin/linkerconfig --target /linkerconfig >/dev/null 2>&1 || echo "linkerconfig failed, using the linker's defaults"
grep -E '^ro.system.build.version.release=' /system/build.prop
echo "== bionic and toybox"
check toybox uname -rm

echo "== binder: this Android's servicemanager and service command"
servicemanager >/data/local/tmp/servicemanager.log 2>&1 &
manager=$!
sleep 2
# Android 14 and up wait for servicemanager.ready first. Android 16 can't look it up in the running
# Android 10's properties, so this times out there.
check timeout 15 service list
kill $manager 2>/dev/null || { echo "servicemanager had died:"; cat /data/local/tmp/servicemanager.log; fail=1; }

# the stand-in for the vendor's 32-bit vndservicemanager has to stay up on vndbinder
servicemanager /dev/vndbinder >/data/local/tmp/vndservicemanager.log 2>&1 &
manager=$!
sleep 2
if kill $manager 2>/dev/null; then
	echo "servicemanager runs on vndbinder"
else
	echo "FAILED: servicemanager on vndbinder died:"
	cat /data/local/tmp/vndservicemanager.log
	fail=1
fi

echo "== ART"
boot=
for jar in art/javalib/core-oj art/javalib/core-libart art/javalib/okhttp art/javalib/bouncycastle \
	art/javalib/apache-xml i18n/javalib/core-icu4j; do
	boot=$boot:/apex/com.android.$jar.jar
done
boot=${boot#:}
check timeout 120 /apex/com.android.art/bin/dalvikvm32 -Xbootclasspath:$boot \
	-Xbootclasspath-locations:$boot -cp /data/local/tmp/hello.dex Hello
[ $fail = 0 ] && echo "ALL OK"
exit $fail
