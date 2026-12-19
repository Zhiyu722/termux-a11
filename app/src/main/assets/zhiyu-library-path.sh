# Official repository ELF RUNPATH entries may still name com.termux.
case ":${LD_LIBRARY_PATH:-}:" in
    *":${PREFIX}/lib:"*) ;;
    *) export LD_LIBRARY_PATH="${PREFIX}/lib${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}" ;;
esac
