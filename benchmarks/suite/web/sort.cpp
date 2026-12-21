#include <iostream>
#include <unordered_set>
#include <vector>
using namespace std;

void quick(const vector<int>& keys, vector<int>& out) {
    if (keys.empty()) return;
    int p = keys[keys.size() / 2];
    vector<int> left, right;
    for (int x : keys) {
        if (x < p) left.push_back(x);
        if (x > p) right.push_back(x);
    }
    quick(left, out);
    out.push_back(p);
    quick(right, out);
}

int main() {
    vector<int> nums, ordered;
    for (int x; cin >> x; ) nums.push_back(x);
    unordered_set<int> seen(nums.begin(), nums.end());
    quick({seen.begin(), seen.end()}, ordered);
    cout << '[';
    for (size_t i = 0; i < ordered.size(); ++i)
        cout << (i ? ", " : "") << ordered[i];
    cout << "]\n" << nums.size() - ordered.size() << '\n';
}
