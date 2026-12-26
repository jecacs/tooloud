"""Generate Too Loud's original GP8 Dead and Heavy accent chord."""

from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZipInfo

FIXTURES = Path(__file__).resolve().parent
SCORE = "Content/score.gpif"

with ZipFile(FIXTURES.parent / "let-ring" / "ring.gp") as original:
    root = ET.fromstring(original.read(SCORE))

high_e = root.find("./Notes/Note[@id='0']")
high_e.remove(high_e.find("LetRing"))
ET.SubElement(high_e, "Accent").text = "4"
low_e = root.find("./Notes/Note[@id='1']/Properties")
ET.SubElement(ET.SubElement(low_e, "Property", name="Muted"), "Enable")

with ZipFile(FIXTURES / "mixed.gp", "w") as archive:
    archive.writestr(ZipInfo("VERSION", (1980, 1, 1, 0, 0, 0)), b"7.0")
    archive.writestr(
        ZipInfo(SCORE, (1980, 1, 1, 0, 0, 0)),
        ET.tostring(root, encoding="utf-8", xml_declaration=True),
    )
