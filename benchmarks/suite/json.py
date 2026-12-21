from array import array
import sys


def decimal(digits):
    assert digits
    value = 0
    for c in digits:
        assert 48 <= c <= 57
        value = value * 10 + c - 48
    return value


class Arena:
    def __init__(self):
        self.pages = []
        self.used = 0

    def alloc_pair(self):
        if self.used % 8192 == 0:
            self.pages.append(array("q", [0]) * 8192)
        self.used += 2
        return self.used - 2

    def __getitem__(self, i):
        return self.pages[i // 8192][i % 8192]

    def __setitem__(self, i, value):
        self.pages[i // 8192][i % 8192] = value


def main():
    source = sys.stdin.buffer
    if source.readline().strip() != b"[":
        raise ValueError("expected JSON array")
    heads = {}
    rows = Arena()
    more = True
    while more:
        item = source.readline().strip()
        more = item.endswith(b",")
        end = len(item) - more
        assert item.startswith(b'{"key":"') and item[end - 1:end] == b"}"
        at = item.find(b'","value":')
        assert at > 8 and end > at + 11
        key = item[8:at]
        value = decimal(item[at + 10:end - 1])
        row = rows.alloc_pair()
        rows[row] = value
        rows[row + 1] = heads.get(key, -1)
        heads[key] = row
    if source.readline().strip() != b"]":
        raise ValueError("expected array terminator")
    checksum = 0
    for key, row in heads.items():
        assert key.startswith(b"g")
        total = 0
        while row >= 0:
            total += rows[row]
            row = rows[row + 1]
        checksum += total * (1 + decimal(key[1:]))
    sys.stdout.buffer.write(f"{checksum}\n".encode("ascii"))


if __name__ == "__main__":
    main()
