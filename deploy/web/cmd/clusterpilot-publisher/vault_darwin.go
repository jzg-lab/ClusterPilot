//go:build darwin && cgo

package main

/*
#cgo LDFLAGS: -framework Security -framework CoreFoundation
#include <CoreFoundation/CoreFoundation.h>
#include <Security/Security.h>

// Fixed, application-specific items. No service or account from the caller.
static OSStatus vault(int slot, int op, unsigned char *buf, int *n) {
    // The ad-hoc CLI uses the login keychain. Per-query LAContext only
    // covers data-protection items. Fail closed instead of prompting in launchd.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    if (SecKeychainSetUserInteractionAllowed(false)!=errSecSuccess) return errSecInteractionNotAllowed;
#pragma clang diagnostic pop
    CFStringRef account;
    switch(slot) {
        case 1: account=CFSTR("registration-v1"); break;
        case 2: account=CFSTR("admission-v1"); break;
        case 3: account=CFSTR("health-test-v1"); break;
        default: return errSecParam;
    }
    CFMutableDictionaryRef q=CFDictionaryCreateMutable(NULL,0,&kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);
    if(!q) return errSecAllocate;
    CFDictionarySetValue(q,kSecClass,kSecClassGenericPassword);
    CFDictionarySetValue(q,kSecAttrService,CFSTR("org.clusterpilot.publisher"));
    CFDictionarySetValue(q,kSecAttrAccount,account);
    OSStatus s=errSecParam;
    if(op==1 && *n>0) {
        CFDataRef data=CFDataCreate(NULL,buf,*n);
        if(data){
            CFDictionarySetValue(q,kSecValueData,data);
            s=SecItemAdd(q,NULL);
            CFRelease(data);
        }
    } else if(op==2) {
        CFDictionarySetValue(q,kSecMatchLimit,kSecMatchLimitOne);
        CFDictionarySetValue(q,kSecReturnData,kCFBooleanTrue);
        CFTypeRef result=NULL;
        s=SecItemCopyMatching(q,&result);
        if(s==errSecSuccess){
            if(!result || CFGetTypeID(result)!=CFDataGetTypeID() || CFDataGetLength(result)<=0 || CFDataGetLength(result)>*n) {
                s=errSecDecode;
            } else {
                *n=(int)CFDataGetLength(result);
                CFDataGetBytes(result,CFRangeMake(0,*n),buf);
            }
        }
        if(result) CFRelease(result);
    } else if(op==3 && (slot==3 || slot==2)) {
        s=SecItemDelete(q);
        if(s==errSecItemNotFound) s=errSecSuccess;
    }
    CFRelease(q);
    return s;
}
*/
import "C"
import "unsafe"

func access(slot, op int, b []byte) (int, bool) {
	if len(b) == 0 || len(b) > 8192 {
		return 0, false
	}
	n := C.int(len(b))
	s := C.vault(C.int(slot), C.int(op), (*C.uchar)(unsafe.Pointer(&b[0])), &n)
	return int(n), s == 0
}
