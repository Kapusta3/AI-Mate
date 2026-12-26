const fs = require("fs"),
  buf = fs.readFileSync(
    require("path").join(__dirname, "../../assets/models/inka.vrm"),
  ),
  n = buf.readUInt32LE(12),
  g = JSON.parse(buf.toString("utf8", 20, 20 + n)),
  bin = buf.subarray(28 + n);
if (
  require("crypto").createHash("sha256").update(buf).digest("hex") !==
  "a7ea2f7a16ff35ebd2e4be5f00018d1ab1f5fbca5ab0bfec00d55172893c2136"
)
  throw Error("VRM profile changed. Check bone indices and bind pose before exporting.");
module.exports = { fs, g, buf, bin };
