#!/data/data/com.zhiyu.termux/files/usr/bin/bash
set -eu

# Official Termux .deb archives store files below data/data/com.termux.
# A renamed application cannot write that sibling private directory, so
# translate the archive's data root before invoking the real dpkg.
prefix="${TERMUX_PREFIX:-/data/data/com.zhiyu.termux/files/usr}"
real_dpkg="$prefix/libexec/zhiyu-private-tools/dpkg"
dpkg_deb="${DPKG_DEB:-$prefix/libexec/zhiyu-private-tools/dpkg-deb}"
old_root=/data/data/com.termux
old_root_relative=${old_root#/}
private_root="${prefix%/files/usr}"
new_root="/data/data/$(basename "$private_root")"

# Keep package maintenance commands usable even when an existing shell was
# started before the renamed app wrote its refreshed environment file.
export LD_LIBRARY_PATH="$prefix/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PATH="$prefix/libexec/zhiyu-dpkg-helpers:$PATH"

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
    # dpkg-deb prints archive members with a leading "./", for example
    # ./data/data/com.termux/files/usr/bin/rm. Match the archive-relative
    # path instead of the absolute runtime path or these packages are skipped.
    if ! "$dpkg_deb" -c "$input" 2>/dev/null | grep -Fq "$old_root_relative/"; then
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
    #
    # Do not use `sed -i` here. Android's sed tries to assign an SELinux
    # creation context to its temporary file, which is denied for an app's
    # private data directory and produces one warning for every text file.
    # Streaming sed output into a temporary file and copying it back keeps the
    # original inode/context and avoids that warning.
    rewrite_text_file() {
        local file="$1"
        local temporary
        # Keep generated files outside data/control so the find pipeline cannot
        # discover and rewrite its own temporary file.
        temporary=$(mktemp "$temp_root/rewrite.XXXXXX")
        if ! sed "s|$old_root|$new_root|g" "$file" > "$temporary"; then
            rm -f "$temporary"
            return 1
        fi
        if ! cat "$temporary" > "$file"; then
            rm -f "$temporary"
            return 1
        fi
        rm -f "$temporary"
    }
    while IFS= read -r -d '' file; do
        if grep -Iq . "$file"; then
            rewrite_text_file "$file"
        fi
    done < <(find "$data" "$control" -type f -size -4M -print0)

    # dpkg requires maintainer scripts to be executable. Some third-party
    # archives lose the executable bit while being repacked, so restore it
    # before copying the control directory into the rewritten archive.
    for script in preinst postinst prerm postrm; do
        if [ -f "$control/$script" ]; then
            chmod 0755 "$control/$script"
        fi
    done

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

status=0
"$real_dpkg" "${rewritten[@]}" || status=$?
for tool in "$prefix/libexec/zhiyu-private-tools/"*; do
    name="${tool##*/}"
    if [ "$name" = dpkg ]; then tool="$prefix/libexec/zhiyu-dpkg"; fi
    cp "$tool" "$prefix/bin/$name.zhiyu-tmp"
    chmod 0700 "$prefix/bin/$name.zhiyu-tmp"
    mv -f "$prefix/bin/$name.zhiyu-tmp" "$prefix/bin/$name"
done
exit "$status"
