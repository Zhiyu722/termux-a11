#!/data/data/com.zhiyu.termux/files/usr/bin/bash
set -eu

# Official Termux .deb archives store files below data/data/com.termux.
# A renamed application cannot write that sibling private directory, so
# translate the archive's data root before invoking the real dpkg.
prefix="${TERMUX_PREFIX:-/data/data/com.zhiyu.termux/files/usr}"
real_dpkg="$prefix/bin/dpkg"
dpkg_deb="${DPKG_DEB:-$prefix/bin/dpkg-deb}"
old_root=/data/data/com.termux
private_root="${prefix%/files/usr}"
new_root="/data/data/$(basename "$private_root")"

if [ ! -x "$real_dpkg" ] || [ ! -x "$dpkg_deb" ]; then
    echo "zhiyu-dpkg: missing dpkg tools under $prefix" >&2
    exit 127
fi

temp_root=""
rewritten=()
cleanup() {
    if [ -n "$temp_root" ] && [ -d "$temp_root" ]; then
        rm -rf "$temp_root"
    fi
}
trap cleanup EXIT HUP INT TERM

rewrite_deb() {
    local input="$1"
    if ! "$dpkg_deb" -c "$input" 2>/dev/null | grep -Fq "$old_root/"; then
        rewritten+=("$input")
        return
    fi

    if [ -z "$temp_root" ]; then
        temp_root="${TMPDIR:-/tmp}/zhiyu-dpkg.XXXXXX"
        temp_root=$(mktemp -d "$temp_root")
    fi
    local slot="$temp_root/$(basename "$input")"
    local data="$temp_root/data-$(printf '%s' "${#rewritten[@]}")"
    local control="$temp_root/control-$(printf '%s' "${#rewritten[@]}")"
    mkdir -p "$data" "$control"
    "$dpkg_deb" -x "$input" "$data"
    "$dpkg_deb" -e "$input" "$control"

    local old_dir="$data${old_root}"
    local new_dir="$data${new_root}"
    if [ -d "$old_dir" ]; then
        mkdir -p "$(dirname "$new_dir")"
        mv "$old_dir" "$new_dir"
    fi

    # Rewrite absolute symlink targets as well as regular text files.
    while IFS= read -r -d '' link; do
        target=$(readlink "$link")
        case "$target" in
            *"$old_root"*)
                target="${target//$old_root/$new_root}"
                rm -f "$link"
                ln -s "$target" "$link"
                ;;
        esac
    done < <(find "$data" "$control" -type l -print0)

    # Rewrite text control scripts and text payloads. Binary files are skipped.
    while IFS= read -r -d '' file; do
        if grep -Iq . "$file"; then
            sed -i "s|$old_root|$new_root|g" "$file"
        fi
    done < <(find "$data" "$control" -type f -size -4M -print0)
    mkdir -p "$data/DEBIAN"
    cp -a "$control"/. "$data/DEBIAN/"
    "$dpkg_deb" -b --root-owner-group "$data" "$slot" >/dev/null
    rewritten+=("$slot")
}

for argument in "$@"; do
    case "$argument" in
        *.deb) rewrite_deb "$argument" ;;
        *) rewritten+=("$argument") ;;
    esac
done

"$real_dpkg" "${rewritten[@]}"
status=$?
exit "$status"
