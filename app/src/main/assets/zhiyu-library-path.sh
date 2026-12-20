# Reuse the same Rust runtime policy for login shells restored from older app versions.
# The exporter emits only fixed environment names and shell-quoted values.
if [ -x "${PREFIX}/libexec/zhiyu-dpkg" ]; then
    if _zhiyu_runtime_env=$("${PREFIX}/libexec/zhiyu-dpkg" --zhiyu-print-environment); then
        eval "$_zhiyu_runtime_env"
    fi
    unset _zhiyu_runtime_env
fi
