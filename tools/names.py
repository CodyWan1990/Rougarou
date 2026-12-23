"""How files taken from paw2-shell are renamed for Rougarou. Used by port-audit.py to compare them."""
import re


def plain(text):
    """Identifiers, commands and paths."""
    for old, new in (
        ("~/.config/paw2-shell/", "~/.config/rougarou/shell/"),
        ("PAW2_SHELL_", "ROUGAROU_"),
        ("PAW2-SHELL", "ROUGAROU"),
        ("paw2-shell", "rougarou"),
        ("paw2", "rougarou"),
        ("Paw2", "Rougarou"),
    ):
        text = text.replace(old, new)
    return text


def shown(text):
    """Sentences: the name is capitalised, unless it is a command, a path or an identifier."""
    text = re.sub(r"~/\.config/paw2-shell/", "~/.config/rougarou/shell/", text)
    text = re.sub(r"(?<=bin/)paw2-shell|paw2-shell(?= (?:config|msg)\b)|paw2(?=-terminal)", "rougarou", text)
    return plain(re.sub(r"paw2-shell|paw2(?![\w-])", "Rougarou", text))


def renamed(name, data):
    """The contents of an asset under its new name."""
    try:
        text = data.decode()
    except UnicodeDecodeError:
        return data
    if name.startswith("translations/"):
        # Keys are identifiers, values are read by people.
        text = re.sub(r'"(?:[^"\\]|\\.)*"(\s*:)?', lambda m: (plain if m[1] else shown)(m[0]), text)
    else:
        text = plain(text)
    return text.encode()
