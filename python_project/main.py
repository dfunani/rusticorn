import requests

r = requests.post("http://127.0.0.1:1236/hello-world?filter=true", json={"name": "John23", "j": "h"})
print(r.status_code)
print(r.headers)
with open("response.html", "w") as f:
    f.write(r.text)
