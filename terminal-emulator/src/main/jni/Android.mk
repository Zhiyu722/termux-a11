LOCAL_PATH:= $(call my-dir)
include $(CLEAR_VARS)
LOCAL_MODULE:= zhiyu_termux_core
LOCAL_SRC_FILES:= ../../../../rust/termux-core/target/aarch64-linux-android/release/libzhiyu_termux_core.a
include $(PREBUILT_STATIC_LIBRARY)

include $(CLEAR_VARS)
LOCAL_MODULE:= libtermux
LOCAL_SRC_FILES:= termux.c
LOCAL_STATIC_LIBRARIES:= zhiyu_termux_core
LOCAL_LDLIBS:= -ldl -lm -llog
include $(BUILD_SHARED_LIBRARY)
