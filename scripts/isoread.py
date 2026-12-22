"""Read files out of an Ubuntu ISO without mounting it. Standard library only."""
import lzma, struct, subprocess, zlib


def iso_files(f):
    """Map of path -> (offset, size) for every file in an ISO 9660 image."""
    f.seek(16 * 2048)
    root = f.read(2048)[156:190]
    out = {}

    def loc(r):
        return struct.unpack("<I", r[2:6])[0] * 2048, struct.unpack("<I", r[10:14])[0]

    def walk(prefix, off, size):
        f.seek(off)
        d, i = f.read(size), 0
        while i < size:
            n = d[i]
            if n == 0:  # records never cross a sector
                i = (i // 2048 + 1) * 2048
                continue
            r = d[i:i + n]
            i += n
            nl = r[32]
            if r[33:33 + nl] in (b"\0", b"\1"):
                continue
            name = r[33:33 + nl].decode("latin1").split(";")[0]
            ext, j = r[33 + nl + (1 - nl % 2):], 0
            while j + 4 <= len(ext) and ext[j + 2]:  # Rock Ridge long names
                if ext[j:j + 2] == b"NM":
                    name = ext[j + 5:j + ext[j + 2]].decode()
                j += ext[j + 2]
            if r[25] & 2:
                walk(f"{prefix}/{name}", *loc(r))
            else:
                out[f"{prefix}/{name}"] = loc(r)

    walk("", *loc(root))
    return out


class Squashfs:
    def __init__(self, f, base):
        self.f, self.base, self.cache, self.dirs = f, base, {}, {}
        s = struct.unpack("<IIIIIHHHHHHQQQQQQQQ", self.at(0, 96))
        if s[0] != 0x73717368 or s[9] != 4:
            raise SystemExit("The ISO's filesystem is not squashfs 4")
        self.block, comp, root = s[3], s[5], s[11]
        self.comp = {1: "gzip", 4: "xz", 6: "zstd"}[comp]
        self.t_inode, self.t_dir, self.t_frag = s[15], s[16], s[17]
        self.root = self.inode(root)

    def at(self, off, n):
        self.f.seek(self.base + off)
        return self.f.read(n)

    def unpack(self, b):
        if self.comp == "gzip":
            return zlib.decompress(b)
        if self.comp == "xz":
            return lzma.decompress(b)
        return subprocess.run(["zstd", "-dcq"], input=b, stdout=subprocess.PIPE, check=True).stdout

    def read_meta(self, block, off, n):
        out = b""
        while len(out) < n:
            if block not in self.cache:
                h = struct.unpack("<H", self.at(block, 2))[0]
                raw = self.at(block + 2, h & 0x7FFF)
                self.cache[block] = (raw if h & 0x8000 else self.unpack(raw), block + 2 + len(raw))
            d, nxt = self.cache[block]
            out += d[off:off + n - len(out)]
            block, off = nxt, max(0, off - len(d))
        return out

    def inode(self, ref):
        blk, off = self.t_inode + (ref >> 16), ref & 0xFFFF
        def get(fmt, at):
            return struct.unpack(fmt, self.read_meta(blk, off + at, struct.calcsize(fmt)))
        kind = get("<H", 0)[0]
        if kind == 1:
            b, _, size, o, _ = get("<IIHHI", 16)
            return "dir", b, o, size
        if kind == 8:
            _, size, b, _, _, o, _ = get("<IIIIHHI", 16)
            return "dir", b, o, size
        if kind in (2, 9):
            if kind == 2:
                (start, frag, foff, size), at = get("<IIII", 16), 32
            else:
                (start, size, _, _, frag, foff, _), at = get("<QQQIIII", 16), 56
            n = size // self.block if frag != 0xFFFFFFFF else -(-size // self.block)
            return "file", start, size, frag, foff, get(f"<{n}I", at)
        if kind in (3, 10):
            n = get("<I", 20)[0]
            return "link", self.read_meta(blk, off, 24 + n)[24:].decode()
        return ("other",)

    def listdir(self, path):
        """Map of name -> inode reference for a directory (no links in the path)."""
        path = "/" + path.strip("/")
        if path not in self.dirs:
            node = self.find(path) if path != "/" else self.root
            self.dirs[path] = dict(self.ls(node))
        return self.dirs[path]

    def node(self, path):
        """The inode at a path, or None. Does not follow links."""
        head, _, name = path.rstrip("/").rpartition("/")
        ref = self.listdir(head).get(name)
        return None if ref is None else self.inode(ref)

    def ls(self, node):
        _, b, o, size = node
        d, i = self.read_meta(self.t_dir + b, o, size - 3) if size > 3 else b"", 0
        while i < len(d):
            count, start, _ = struct.unpack("<III", d[i:i + 12])
            i += 12
            for _ in range(count + 1):
                off, _, _, ns = struct.unpack("<HhHH", d[i:i + 8])
                yield d[i + 8:i + 9 + ns].decode(), (start << 16) | off
                i += 9 + ns

    def find(self, path):
        node = self.root
        for part in path.strip("/").split("/"):
            node = self.inode(dict(self.ls(node))[part])
        return node

    def data(self, off, n):
        size = n & 0xFFFFFF
        if size == 0:
            return b"\0" * self.block
        b = self.at(off, size)
        return b if n & (1 << 24) else self.unpack(b)

    def read(self, path):
        _, off, size, frag, foff, sizes = self.find(path)
        out = []
        for s in sizes:
            out.append(self.data(off, s))
            off += s & 0xFFFFFF
        if frag != 0xFFFFFFFF:
            table = struct.unpack("<Q", self.at(self.t_frag + 8 * (frag // 512), 8))[0]
            start, n, _ = struct.unpack("<QII", self.read_meta(table, frag % 512 * 16, 16))
            out.append(self.data(start, n)[foff:foff + size % self.block])
        data = b"".join(out)[:size]
        if len(data) != size:
            raise SystemExit(f"{path}: damaged in the ISO")
        return data
